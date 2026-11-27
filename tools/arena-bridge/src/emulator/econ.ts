// The emulator's economy: the program's `econ` ops 6–10 and `p6` op 16 over the real Market / DropQueue /
// ChipBalance byte layouts (programs/fall_rush/src/econ.rs, p6.rs on cp/e-settle), the Ephemeral SPL top-up, and the
// gated drop ingestion (gate.rs G-5 + v1.2 P1). Ported rule by rule from the Rust so the bridge's settlement and
// refund paths run against the same outcomes:
// - `settle` / `owed` / `payout`: exact (labels, refund flags, the harden #12 early-end Qualify rule, pro-rata rounding);
// - `bet_window`: exact, over the Match the emulator mirrors during play like `sim::mirror_match` (current_round,
//   RoundActive / RoundResolved / Completed, slots, champion) from a scripted director (`planState`: the fixture's
//   World bytes are replayed, not simulated, so the round structure is a script: 4 rounds of B/4 beats, or a
//   final_only Final), and the WorldAcc mirrors it sets (round 139, round phase 199, director phase 138);
// - `buy_drop`: exact (Final RUSH only: World round 4 and round phase RUSH, caps, cooldown, `drops::on_sale(k, t30)`
//   with t30 from the scripted RUSH tick, prices);
// - `write_receipt`: the program's checks (accounts, World / DropQueue arena, status, the arena's match, markets PAID,
//   map keys) and the receipt's drop count / drop spend / WRITTEN | MARKETS / NO_CROWN; NOT modelled: receipt_extras
//   (bets hash, sealed entries), map_hash, drop_log hash, final transcript / placements, core_version, wallets, trust,
//   the W3c `vault::on_receipt` (VAULT flag, NO_CROWN cleared for an agent champion with a claim key);
// - `commit_econ`: a = 1 commits counted per account, the fee from the 26th commit taken from the DropQueue's lamports;
//   a = 0 fails from the 11th commit (MagicBlock's cap for an account without a fee payer).
// NOT the program: no rent, no Anchor account validation beyond keys / owners the rules name.
import { PublicKey } from "@solana/web3.js";
import { ARENA, ARENA_STATUS, MATCH, RFLAG, WORLD, XFLAG } from "../layout.ts";
import type { Pdas } from "../ix.ts";
import { CHIPS, DQ, DROP, EconPdas, LABEL, MARKET, MARKETS, MATCH_ECON, MSTATUS, ONE_RUSH, RECEIPT_FLAGS, RFLAG_WRITTEN, SESSION_KEYS, owed, rentExempt } from "../markets.ts";

export const SLOTS_OFF = 214; // Match.slots: [SlotResult; 20] × 4 B (state, round, placement, reason)
export const SLOT = { EMPTY: 0, ALIVE: 1, QUALIFIED: 2, ELIMINATED: 3 } as const;
const MS = { CREATED: 0, DEALING: 1, DEALT: 2, ROUND_ACTIVE: 3, ROUND_RESOLVED: 4, COMPLETED: 5, ABORTED: 6 } as const;
const MATCH_SIM_STARTED = 0x20;
/** rush-core director phases / round phases the script uses */
export const DP = { ROUND_INTRO: 5, ROUND_ACTIVE: 6, ROUND_RESULT: 7, INTERMISSION: 8, CHAMPION: 9, DONE: 11 } as const;
export const RP = { COUNTDOWN: 2, RUSH: 3, ENDED: 4 } as const;
export interface PlanState { round: number; dir: number; rphase: number }
/** The scripted director: the state after beat `beat` (−1 = at the start) of a `B`-beat match. Full match: rounds 1–3
 * of L = ⌊B/4⌋ beats (intro, RUSH × (L − 3), result, intermission), then the Final (intro, RUSH…, CHAMPION, DONE).
 * final_only: the Final only (intro × 2, RUSH…, CHAMPION, DONE). */
export function planState(finalOnly: boolean, beat: number, B: number): PlanState {
  const last = B - 1;
  if (beat >= last) return { round: 4, dir: DP.DONE, rphase: RP.ENDED };
  if (beat === last - 1) return { round: 4, dir: DP.CHAMPION, rphase: RP.ENDED };
  if (finalOnly) return beat < 2 ? { round: 4, dir: DP.ROUND_INTRO, rphase: RP.COUNTDOWN } : { round: 4, dir: DP.ROUND_ACTIVE, rphase: RP.RUSH };
  const L = Math.floor(B / 4);
  if (beat < 0) return { round: 1, dir: DP.ROUND_INTRO, rphase: RP.COUNTDOWN };
  const r = Math.min(4, Math.floor(beat / L) + 1), j = beat - (r - 1) * L;
  if (j === 0) return { round: r, dir: DP.ROUND_INTRO, rphase: RP.COUNTDOWN };
  if (r === 4) return { round: 4, dir: DP.ROUND_ACTIVE, rphase: RP.RUSH };
  if (j <= L - 3) return { round: r, dir: DP.ROUND_ACTIVE, rphase: RP.RUSH };
  return { round: r, dir: j === L - 2 ? DP.ROUND_RESULT : DP.INTERMISSION, rphase: RP.ENDED };
}
/** Who is out after round r (the script): the non-champion slots high to low, 4 / 3 / 2 per round, the other finalists
 * in round 4; final_only: every non-finalist in round 3, the other finalists in round 4. */
export function eliminations(finalists: number[] | null, champion: number, n: number): Map<number, number> {
  const out = new Map<number, number>();
  if (finalists) { for (let s = 0; s < n; s++) if (!finalists.includes(s)) out.set(s, 3); else if (s !== champion) out.set(s, 4); return out; }
  const others = Array.from({ length: n }, (_, s) => n - 1 - s).filter((s) => s !== champion);
  others.forEach((s, i) => out.set(s, i < 4 ? 1 : i < 7 ? 2 : i < 9 ? 3 : 4));
  return out;
}
const ERR = { Unauthorized: 6000, InvalidStatus: 6002, InvalidSlot: 6005, SlotNotAlive: 6006, RoundNotResolved: 6009, BadMap: 6021, BadArenaState: 6025, SessionInvalid: 6027, InsufficientChips: 6029, MarketClosed: 6030, MarketFull: 6031, BetTooSmall: 6032, MarketBusy: 6033, InvalidDrop: 6034, DropClosed: 6035, DropCap: 6036, DropCooldown: 6037, ReceiptNotReady: 6038, NothingToMint: 6039, SealedPending: 6040 } as const;

export interface Acc { owner: string; data: Buffer }
export interface Host {
  pdas: Pdas;
  get(k: PublicKey | string): Acc | undefined;
  put(k: PublicKey, data: Buffer, owner?: string): void;
  lamports: Map<string, number>;
}
type K = { key: string; w: boolean; s: boolean };
type R = { err?: number | string; cu: number };

/** What `end_sim` writes into the Match (the director's result); tests set it before the end. */
export interface Results { currentRound: number; slots: { state: number; round: number }[] }

interface EconState {
  /** arena key → purchases already in the World (`drops::queued`) */
  ingested: Map<string, number>;
  /** every drop that entered a World: the beat whose first tick took it in */
  dropLog: { arena: string; index: number; kind: number; beat: number; tick: number; trigger: number }[];
  /** account → commits landed (MagicBlock nonce) */
  commits: Map<string, number>;
  /** fees MagicBlock took from the DropQueue */
  feesTaken: number;
  /** arena key → the scripted match: final_only finalists (null = full), the tick the Final's RUSH started */
  plan: Map<string, { finalists: number[] | null; rushTick: number | null }>;
}

export class EconEmu {
  readonly h: Host;
  readonly e: EconPdas;
  readonly program: string;
  /** effects of landed transactions only: `snap` / `restore` around every transaction (a failed or lost one counts nothing) */
  st: EconState = { ingested: new Map(), dropLog: [], commits: new Map(), feesTaken: 0, plan: new Map() };
  get ingested() { return this.st.ingested; }
  get dropLog() { return this.st.dropLog; }
  get commits() { return this.st.commits; }
  get feesTaken() { return this.st.feesTaken; }
  /** override of the director's result written at end_sim (tests of the settle rules) */
  results: Results | null = null;
  /** beats of the replayed match (the fixture's) */
  beats = 24;
  champion = 3;
  snap(): EconState { const s = this.st; return { ingested: new Map(s.ingested), dropLog: [...s.dropLog], commits: new Map(s.commits), feesTaken: s.feesTaken, plan: new Map([...s.plan].map(([k, v]) => [k, { ...v }])) }; }
  restore(s: EconState) { this.st = s; }

  constructor(h: Host) { this.h = h; this.e = new EconPdas(h.pdas); this.program = h.pdas.program.toBase58(); }

  // ------------------------------------------------------------------ set-up (init_econ + delegate, what setupEcon does)
  setupArena(id: number, arena: PublicKey, dqLamports = rentExempt(DQ.LEN) + 30_000_000) {
    for (let k = 0; k < MARKETS; k++) {
      const d = Buffer.alloc(MARKET.LEN);
      arena.toBuffer().copy(d, MARKET.ARENA);
      d[MARKET.ID] = id; d[MARKET.KIND] = k === 0 ? 0 : k === 1 ? 1 : 2; d[MARKET.ROUND] = k >= 2 ? k - 1 : 4; d[MARKET.STATUS] = MSTATUS.IDLE;
      this.h.put(this.e.market(id, k), d);
    }
    const dq = Buffer.alloc(DQ.LEN);
    arena.toBuffer().copy(dq, DQ.ARENA);
    const dk = this.h.pdas.drops(arena);
    this.h.put(dk, dq);
    this.h.lamports.set(dk.toBase58(), dqLamports);
  }
  /** A delegated ChipBalance with `balance` chips (init_chips + faucet). */
  fundChips(wallet: PublicKey, balance: bigint) {
    const d = Buffer.alloc(CHIPS.LEN);
    wallet.toBuffer().copy(d, CHIPS.WALLET);
    d.writeBigUInt64LE(balance, CHIPS.BALANCE);
    this.h.put(this.e.chips(wallet), d);
  }
  balance(wallet: PublicKey) { return this.h.get(this.e.chips(wallet))!.data.readBigUInt64LE(CHIPS.BALANCE); }
  /** A SessionTokenV2 (session-keys 3.1.1 layout: authority, target_program, session_signer, fee_payer, valid_until). */
  putSessionToken(signer: PublicKey, wallet: PublicKey, validUntil: number, target = this.h.pdas.program) {
    const d = Buffer.alloc(8 + 32 * 4 + 8);
    wallet.toBuffer().copy(d, 8); target.toBuffer().copy(d, 40); signer.toBuffer().copy(d, 72); signer.toBuffer().copy(d, 104);
    d.writeBigInt64LE(BigInt(validUntil), 136);
    const k = this.e.sessionToken(signer, wallet);
    this.h.put(k, d, SESSION_KEYS.toBase58());
    return k;
  }

  // ------------------------------------------------------------------ hooks from the gated instructions
  /** gated start_sim / start_final: a full on-chain match (MATCH_SIM_STARTED); start_sim: every seat alive;
   * start_final: the 3 finalists alive, every other seat eliminated in round 3 (director::start_final); no drop yet */
  onStart(arena: string, a: Buffer, w: Buffer, m: Buffer, finalists: number[] | null) {
    this.st.ingested.set(arena, 0);
    this.st.plan.set(arena, { finalists, rushTick: null });
    m[MATCH.FLAGS] |= MATCH_SIM_STARTED;
    for (let s = 0; s < m[MATCH.PLAYER_COUNT] && s < 20; s++) {
      const out = finalists && !finalists.includes(s);
      m[SLOTS_OFF + 4 * s] = out ? SLOT.ELIMINATED : SLOT.ALIVE; m[SLOTS_OFF + 4 * s + 1] = out ? 3 : 0;
    }
    this.mirror(arena, a, w, m, -1);
  }
  /** `sim::mirror_match` at a phase change (here: at the start and at every gate) from the scripted director */
  mirror(arena: string, a: Buffer, w: Buffer, m: Buffer | undefined, beat: number) {
    const p = this.st.plan.get(arena);
    if (!p) return;
    const ps = planState(!!p.finalists, beat, this.beats);
    w[WORLD.ROUND] = ps.round; w[WORLD.ROUND_PHASE] = ps.rphase; w[WORLD.PHASE] = ps.dir;
    if (ps.round === 4 && ps.rphase === RP.RUSH && p.rushTick === null) p.rushTick = a.readUInt32LE(ARENA.GATE_TICK);
    if (!m || m[MATCH.STATUS] === MS.ABORTED) return; // harden #12: Aborted is final
    const n = Math.min(m[MATCH.PLAYER_COUNT], 20);
    // the round whose result is known after this beat: every round before `ps.round`, and `ps.round` from its result on
    const known = ps.dir >= DP.ROUND_RESULT ? ps.round : ps.round - 1;
    const out = eliminations(p.finalists, this.champion, n);
    for (let s = 0; s < n; s++) {
      const r = out.get(s);
      if (r !== undefined && r <= known) { m[SLOTS_OFF + 4 * s] = SLOT.ELIMINATED; m[SLOTS_OFF + 4 * s + 1] = r; }
      else if (!(p.finalists && r === 3)) { m[SLOTS_OFF + 4 * s] = SLOT.ALIVE; m[SLOTS_OFF + 4 * s + 1] = ps.round; }
    }
    m[MATCH.CURRENT_ROUND] = ps.round;
    m[MATCH.STATUS] = ps.dir <= DP.ROUND_ACTIVE ? MS.ROUND_ACTIVE : ps.dir <= DP.INTERMISSION ? MS.ROUND_RESOLVED : MS.COMPLETED;
    if (ps.dir >= DP.CHAMPION) { m[MATCH.CHAMPION] = this.champion; m[SLOTS_OFF + 4 * this.champion + 2] = 1; }
  }
  /** end_sim: a test's override of the director's result (champion already written by the caller) */
  onEnd(m: Buffer, champion: number) {
    const r = this.results; // default: the mirrored (scripted) result stays
    if (!r) return;
    m[MATCH.CURRENT_ROUND] = r.currentRound;
    r.slots.forEach((x, s) => { m[SLOTS_OFF + 4 * s] = x.state; m[SLOTS_OFF + 4 * s + 1] = x.round; m[SLOTS_OFF + 4 * s + 2] = s === champion ? 1 : 0; });
  }
  /** advance_beat (v1.2 P2: the DropQueue key was checked by the caller): the cut = DropQueue.count when it is this
   * arena's for the arena's match, else unchanged */
  onAdvance(a: Buffer, arenaKey: string, dqKey: string | undefined) {
    const dq = dqKey ? this.h.get(dqKey) : undefined;
    // v1.2 CP-07 one-beat lag: cut = what the previous advance announced; announce what is in the queue now
    if (dq && dq.owner === this.program && this.dqFor(dq.data, arenaKey, a)) { a[ARENA.DROP_CUT] = Math.min(a[ARENA.DROP_NEXT], dq.data[DQ.COUNT]); a[ARENA.DROP_NEXT] = dq.data[DQ.COUNT]; }
  }
  private dqFor(d: Buffer, arenaKey: string, a: Buffer) {
    return new PublicKey(d.subarray(DQ.ARENA, DQ.ARENA + 32)).toBase58() === arenaKey && d.subarray(DQ.MATCH, DQ.MATCH + 32).equals(a.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32));
  }
  /** Part 0 of a beat's first tick (G-5 + v1.2 P1). Returns false = the crank is a BAD_ACCOUNTS no-op (a cut ahead of
   * the World and no DropQueue at index 21). */
  onFirstTick(a: Buffer, arenaKey: string, dqKey: string | undefined, beat: number, tick: number): boolean {
    const have = this.st.ingested.get(arenaKey) ?? 0, cut = a[ARENA.DROP_CUT];
    if (cut <= have) return true;
    const dq = dqKey ? this.h.get(dqKey) : undefined;
    if (!dq || dqKey !== this.h.pdas.drops(new PublicKey(arenaKey)).toBase58() || dq.owner !== this.program || !this.dqFor(dq.data, arenaKey, a)) return false;
    const end = Math.min(cut, dq.data[DQ.COUNT], 8);
    for (let i = have; i < end; i++) this.st.dropLog.push({ arena: arenaKey, index: i, kind: dq.data[DQ.BUYS + DQ.BUY * i + 36], beat, tick, trigger: tick + 1 + DROP.TELEGRAPH });
    this.st.ingested.set(arenaKey, end);
    return true;
  }
  /** finalize_match: a Completed match with an economy (P5 0.5), or (W3c) any Completed GATED match, needs the receipt */
  finalizeErr(m: Buffer, gatedW3c: boolean): number | 0 {
    if (m[MATCH.STATUS] !== MS.COMPLETED) return 0;
    if ((m[MATCH.FLAGS] & MATCH_ECON || gatedW3c) && !(m[RECEIPT_FLAGS] & RFLAG_WRITTEN)) return ERR.ReceiptNotReady;
    return 0;
  }

  // ------------------------------------------------------------------ econ(op, a, b) / p6(16)
  econ(k: K[], op: number, a: bigint, b: bigint, now: number): R {
    const signer = k[0];
    const rest = k.slice(1);
    switch (op) {
      case 6: return this.openMarkets(signer, rest);
      case 7: return this.placeBet(signer, rest, Number(a > 255n ? 255n : a), b, now);
      case 8: return this.settle(rest);
      case 9: return this.buyDrop(signer, rest, Number(a > 255n ? 255n : a), now);
      case 10: return this.writeReceipt(rest);
      case 11: return this.mintRewards(rest, Number(a > 255n ? 255n : a));
      default: return { err: ERR.InvalidSlot, cu: 3_000 };
    }
  }
  p6(k: K[], op: number, a: bigint): R {
    if (op !== 16) return { err: ERR.InvalidSlot, cu: 3_000 };
    const rest = k.slice(1), fixed = a === 1n ? 4 : 2;
    if (a > 1n || rest.length < fixed + 1 || rest.length > fixed + MARKETS + 1) return { err: ERR.InvalidSlot, cu: 5_000 };
    const accs = rest.slice(0, rest.length - fixed);
    for (const x of accs) {
      const acc = this.h.get(x.key);
      if (!acc || acc.owner !== this.program || !x.w) return { err: ERR.InvalidSlot, cu: 5_000 };
    }
    if (a === 1n) {
      const payer = this.h.get(rest[rest.length - 4].key);
      if (!payer) return { err: ERR.InvalidSlot, cu: 5_000 };
      const arena = new PublicKey(payer.data.subarray(DQ.ARENA, DQ.ARENA + 32));
      if (this.h.pdas.drops(arena).toBase58() !== rest[rest.length - 4].key) return { err: ERR.InvalidSlot, cu: 5_000 };
      let fee = 0;
      for (const x of accs) if ((this.st.commits.get(x.key) ?? 0) + 1 > 25) fee += 1_000_000;
      const pk = rest[rest.length - 4].key, have = this.h.lamports.get(pk) ?? 0;
      if (have - fee < rentExempt(DQ.LEN)) return { err: "InsufficientFundsForFee", cu: 20_000 };
      this.h.lamports.set(pk, have - fee);
      this.st.feesTaken += fee;
    } else if (accs.some((x) => (this.st.commits.get(x.key) ?? 0) >= 10)) return { err: { Custom: 0xa0000000 } as unknown as string, cu: 20_000 };
    for (const x of accs) this.st.commits.set(x.key, (this.st.commits.get(x.key) ?? 0) + 1);
    return { cu: 30_000 };
  }
  /** Ephemeral SPL Token ix 20 (lamports delegated transfer): credits the destination (keys[9]) on the rollup. */
  topup(keys: K[], data: Buffer): R {
    if (data[0] !== 20 || !keys[0]?.s) return { err: "InvalidInstructionData", cu: 3_000 };
    const amount = Number(data.readBigUInt64LE(1)), payer = keys[0].key, dest = keys[9].key;
    const bal = this.h.lamports.get(payer) ?? 0;
    if (bal < amount) return { err: "InsufficientFunds", cu: 5_000 };
    this.h.lamports.set(payer, bal - amount);
    this.h.lamports.set(dest, (this.h.lamports.get(dest) ?? 0) + amount);
    return { cu: 20_000 };
  }

  // ------------------------------------------------------------------ ops
  private arenaAuthOk(a: Buffer, signer: K) { return signer.s && a.subarray(ARENA.AUTHORITY, ARENA.AUTHORITY + 32).equals(new PublicKey(signer.key).toBuffer()); }

  private openMarkets(signer: K, r: K[]): R {
    const a = this.h.get(r[0]?.key ?? ""); if (!a) return { err: ERR.BadArenaState, cu: 5_000 };
    if (!this.arenaAuthOk(a.data, signer)) return { err: ERR.Unauthorized, cu: 5_000 };
    const mk = r[7]?.key;
    if (!mk || new PublicKey(a.data.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32)).toBase58() !== mk) return { err: ERR.BadArenaState, cu: 5_000 };
    const id = a.data[ARENA.ID];
    for (let k = 0; k < MARKETS; k++) {
      if (r[2 + k]?.key !== this.e.market(id, k).toBase58()) return { err: ERR.InvalidSlot, cu: 5_000 };
      const m = this.h.get(r[2 + k].key)!.data;
      if (!(m[MARKET.STATUS] === MSTATUS.IDLE || m[MARKET.STATUS] === MSTATUS.PAID || m[MARKET.N_BETS] === 0)) return { err: ERR.MarketBusy, cu: 20_000 };
    }
    for (let k = 0; k < MARKETS; k++) {
      const m = this.h.get(r[2 + k].key)!.data;
      const vault = m.readBigUInt64LE(MARKET.VAULT);
      m.fill(0, MARKET.MATCH);
      new PublicKey(mk).toBuffer().copy(m, MARKET.MATCH); new PublicKey(r[0].key).toBuffer().copy(m, MARKET.ARENA);
      m.writeBigUInt64LE(vault, MARKET.VAULT);
      m[MARKET.ID] = id; m[MARKET.KIND] = k === 0 ? 0 : k === 1 ? 1 : 2; m[MARKET.ROUND] = k >= 2 ? k - 1 : 4; m[MARKET.STATUS] = MSTATUS.OPEN;
    }
    const dq = this.h.get(r[1]?.key ?? "");
    if (!dq || new PublicKey(dq.data.subarray(DQ.ARENA, DQ.ARENA + 32)).toBase58() !== r[0].key) return { err: ERR.BadArenaState, cu: 20_000 };
    new PublicKey(mk).toBuffer().copy(dq.data, DQ.MATCH);
    dq.data[DQ.COUNT] = 0; dq.data.writeUInt32LE(0, DQ.LAST_TICK); dq.data.fill(0, DQ.BUYS);
    const m = this.h.get(mk)!;
    m.data[MATCH.FLAGS] |= MATCH_ECON;
    return { cu: 60_000 };
  }

  /** `acts_for`: the wallet, or a session signer with a valid SessionTokenV2 at `tokenAt` */
  private actsFor(signer: K, wallet: Buffer, tokenAt: K | undefined, nowS: number): number | 0 {
    const t = tokenAt ? this.h.get(tokenAt.key) : undefined;
    if (t && t.owner === SESSION_KEYS.toBase58()) {
      const d = t.data, sk = new PublicKey(signer.key);
      if (!signer.s || !d.subarray(40, 72).equals(this.h.pdas.program.toBuffer()) || !d.subarray(72, 104).equals(sk.toBuffer()) || !d.subarray(8, 40).equals(wallet)) return ERR.SessionInvalid;
      if (tokenAt!.key !== this.e.sessionToken(sk, new PublicKey(wallet)).toBase58()) return ERR.SessionInvalid;
      if (nowS >= Number(d.readBigInt64LE(136))) return ERR.SessionInvalid;
      return 0;
    }
    return signer.s && new PublicKey(signer.key).toBuffer().equals(wallet) ? 0 : ERR.Unauthorized;
  }

  private placeBet(signer: K, r: K[], outcome: number, amount: bigint, now: number): R {
    const c = this.h.get(r[0]?.key ?? ""), mk = this.h.get(r[1]?.key ?? ""), m = this.h.get(r[2]?.key ?? ""), a = this.h.get(r[3]?.key ?? ""), w = this.h.get(r[4]?.key ?? "");
    if (!c || !mk || !m || !a || !w) return { err: ERR.BadArenaState, cu: 5_000 };
    const wallet = c.data.subarray(CHIPS.WALLET, CHIPS.WALLET + 32);
    if (r[0].key !== this.e.chips(new PublicKey(wallet)).toBase58()) return { err: ERR.Unauthorized, cu: 5_000 };
    const se = this.actsFor(signer, wallet, r[5], Math.floor(now / 1000)); if (se) return { err: se, cu: 8_000 };
    if (new PublicKey(mk.data.subarray(MARKET.MATCH, MARKET.MATCH + 32)).toBase58() !== r[2].key) return { err: ERR.MarketClosed, cu: 10_000 };
    if (new PublicKey(mk.data.subarray(MARKET.ARENA, MARKET.ARENA + 32)).toBase58() !== r[3].key) return { err: ERR.BadArenaState, cu: 10_000 };
    const live = a.data.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32).equals(new PublicKey(r[2].key).toBuffer()) && a.data[ARENA.STATUS] === ARENA_STATUS.RUNNING && w.data[WORLD.ROUND] === 4;
    const rushed = live && w.data[WORLD.ROUND_PHASE] >= 3;
    // CP-07: on a GATED arena the Champion market is closed while the World is in RUSH or the open beat has a reveal
    const gatedLock = a.data[ARENA.GATE_MODE] === 1 && (w.data[WORLD.ROUND_PHASE] === RP.RUSH || a.data.readUInt16LE(ARENA.REVEAL_MASK) !== 0);
    const we = this.betWindow(mk.data, m.data, live, rushed, outcome, gatedLock); if (we) return { err: we, cu: 15_000 };
    // op_place_bet: `debit` (InsufficientChips, also for 0) before `add_bet` (BetTooSmall, MarketFull)
    const bal = c.data.readBigUInt64LE(CHIPS.BALANCE);
    if (amount <= 0n || bal < amount) return { err: ERR.InsufficientChips, cu: 15_000 };
    if (amount < ONE_RUSH) return { err: ERR.BetTooSmall, cu: 15_000 };
    // add_bet (aggregated per wallet + outcome, ≤ 64 records)
    const n = mk.data[MARKET.N_BETS];
    let i = 0;
    for (; i < n; i++) { const o = MARKET.BETS + MARKET.BET * i; if (mk.data.subarray(o, o + 32).equals(wallet) && mk.data[o + 40] === outcome) break; }
    if (i === n && n >= 64) return { err: ERR.MarketFull, cu: 20_000 };
    c.data.writeBigUInt64LE(bal - amount, CHIPS.BALANCE);
    c.data.writeBigUInt64LE(c.data.readBigUInt64LE(CHIPS.SPENT) + amount, CHIPS.SPENT);
    c.data.writeUInt32LE(c.data.readUInt32LE(CHIPS.BETS_N) + 1, CHIPS.BETS_N);
    const o = MARKET.BETS + MARKET.BET * i;
    if (i === n) { Buffer.from(wallet).copy(mk.data, o); mk.data[o + 40] = outcome; mk.data[MARKET.N_BETS] = n + 1; }
    mk.data.writeBigUInt64LE(mk.data.readBigUInt64LE(o + 32) + amount, o + 32);
    mk.data.writeBigUInt64LE(mk.data.readBigUInt64LE(MARKET.POOL) + amount, MARKET.POOL);
    mk.data.writeBigUInt64LE(mk.data.readBigUInt64LE(MARKET.STAKE + 8 * outcome) + amount, MARKET.STAKE + 8 * outcome);
    return { cu: 30_000 };
  }

  /** econ.rs `bet_window` (the checks the emulator can see) */
  private betWindow(mk: Buffer, m: Buffer, live: boolean, rushed: boolean, outcome: number, gatedLock = false): number | 0 {
    if (mk[MARKET.STATUS] !== MSTATUS.OPEN) return ERR.MarketClosed;
    if (outcome >= Math.min(m[MATCH.PLAYER_COUNT], 12)) return ERR.InvalidSlot;
    const st = m[MATCH.STATUS], round = m[MATCH.CURRENT_ROUND];
    if (st === MS.COMPLETED || st === MS.ABORTED) return ERR.MarketClosed;
    const slot = m[SLOTS_OFF + 4 * outcome];
    const finalMode = (m[MATCH.FLAGS] & (0x20 | 0x40)) !== 0, chainAll = (m[MATCH.FLAGS] & 0x20) !== 0 && (m[MATCH.FLAGS] & 0x40) === 0;
    switch (mk[MARKET.KIND]) {
      case 0:
        if (gatedLock) return ERR.MarketClosed; // CP-07, after the OPEN / InvalidSlot / status checks (econ.rs order)
        if (round >= 4 || m[MATCH.FLAGS] & 0x40 || (chainAll && live)) if (!(finalMode && live && !rushed)) return ERR.MarketClosed;
        return slot === SLOT.ALIVE || slot === SLOT.QUALIFIED ? 0 : ERR.SlotNotAlive;
      case 1:
        if (!(finalMode && live && !rushed)) return ERR.MarketClosed;
        return slot === SLOT.ALIVE ? 0 : ERR.SlotNotAlive;
      default: {
        const r = mk[MARKET.ROUND];
        let alive = 0;
        for (let s = 0; s < Math.min(m[MATCH.PLAYER_COUNT], 12); s++) if (m[SLOTS_OFF + 4 * s] === SLOT.ALIVE) alive++;
        const open = r === 1 ? round === 0 && st <= MS.DEALT : round === r - 1 && st === MS.ROUND_RESOLVED && alive >= 2;
        if (!open) return ERR.MarketClosed;
        return slot === SLOT.ALIVE ? 0 : ERR.SlotNotAlive;
      }
    }
  }

  /** econ.rs `settle` + `payout` (exact) */
  private settle(r: K[]): R {
    const mkA = this.h.get(r[0]?.key ?? ""), mA = this.h.get(r[1]?.key ?? "");
    if (!mkA || !mA) return { err: ERR.BadArenaState, cu: 5_000 };
    const mk = mkA.data, m = mA.data;
    if (new PublicKey(mk.subarray(MARKET.MATCH, MARKET.MATCH + 32)).toBase58() !== r[1].key) return { err: ERR.MarketClosed, cu: 8_000 };
    if (mk[MARKET.STATUS] === MSTATUS.OPEN) {
      if (mk[MARKET.SEALED] === 1) return { err: ERR.SealedPending, cu: 8_000 };
      const st = m[MATCH.STATUS], round = m[MATCH.CURRENT_ROUND], n = Math.min(m[MATCH.PLAYER_COUNT], 12);
      const finalMode = (m[MATCH.FLAGS] & (0x20 | 0x40)) !== 0, chainAll = (m[MATCH.FLAGS] & 0x20) !== 0 && (m[MATCH.FLAGS] & 0x40) === 0;
      let winners = 0, lab: number;
      if (st === MS.ABORTED) lab = LABEL.ABORTED;
      else if (mk[MARKET.KIND] === 0 || mk[MARKET.KIND] === 1) {
        if (st !== MS.COMPLETED) return { err: ERR.RoundNotResolved, cu: 8_000 };
        const ch = m[MATCH.CHAMPION];
        if (finalMode && ch < 12) { winners = 1 << ch; lab = LABEL.PROGRAM; } else lab = LABEL.CLASSIC_FALLBACK;
      } else {
        const rr = mk[MARKET.ROUND];
        if (st === MS.COMPLETED && round < rr) lab = LABEL.NO_WINNER; // harden #12: the round was never played
        else {
          const done = round > rr || (round === rr && (st === MS.ROUND_RESOLVED || st === MS.COMPLETED));
          if (!done) return { err: ERR.RoundNotResolved, cu: 8_000 };
          for (let s = 0; s < n; s++) { const x = m[SLOTS_OFF + 4 * s], xr = m[SLOTS_OFF + 4 * s + 1]; if (x !== SLOT.EMPTY && !(x === SLOT.ELIMINATED && xr <= rr)) winners |= 1 << s; }
          lab = chainAll ? LABEL.PROGRAM : LABEL.AUTHORITY;
        }
      }
      let ws = 0n;
      for (let o = 0; o < 12; o++) if ((winners >> o) & 1) ws += mk.readBigUInt64LE(MARKET.STAKE + 8 * o);
      mk.writeUInt16LE(winners, MARKET.WINNERS);
      mk.writeBigUInt64LE(ws, MARKET.WINNING);
      mk[MARKET.REFUND] = winners === 0 || ws === 0n ? 1 : 0;
      if (mk[MARKET.REFUND] === 1 && (lab === LABEL.PROGRAM || lab === LABEL.AUTHORITY)) lab = LABEL.NO_WINNER;
      mk[MARKET.LABEL] = lab;
      mk[MARKET.STATUS] = mk[MARKET.N_BETS] === 0 ? MSTATUS.PAID : MSTATUS.SETTLED;
    }
    // payout
    if (mk[MARKET.STATUS] !== MSTATUS.SETTLED && mk[MARKET.STATUS] !== MSTATUS.PAID) return { err: ERR.RoundNotResolved, cu: 8_000 };
    const view = { refund: mk[MARKET.REFUND], winners: mk.readUInt16LE(MARKET.WINNERS), winningStake: mk.readBigUInt64LE(MARKET.WINNING), pool: mk.readBigUInt64LE(MARKET.POOL) };
    for (const x of r.slice(2)) {
      const c = this.h.get(x.key);
      if (!c || !x.w) return { err: ERR.Unauthorized, cu: 10_000 };
      const wallet = c.data.subarray(CHIPS.WALLET, CHIPS.WALLET + 32);
      if (x.key !== this.e.chips(new PublicKey(wallet)).toBase58()) return { err: ERR.Unauthorized, cu: 10_000 };
      for (let i = 0; i < mk[MARKET.N_BETS]; i++) {
        const o = MARKET.BETS + MARKET.BET * i;
        if (mk[o + 41] === 0 && mk.subarray(o, o + 32).equals(wallet)) {
          const v = owed(view, { amount: mk.readBigUInt64LE(o + 32), outcome: mk[o + 40] });
          c.data.writeBigUInt64LE(c.data.readBigUInt64LE(CHIPS.BALANCE) + v, CHIPS.BALANCE);
          c.data.writeBigUInt64LE(c.data.readBigUInt64LE(CHIPS.WON) + v, CHIPS.WON);
          mk[o + 41] = 1;
          mk.writeBigUInt64LE(mk.readBigUInt64LE(MARKET.PAID_TOTAL) + v, MARKET.PAID_TOTAL);
          mk[MARKET.N_PAID]++;
        }
      }
    }
    if (mk[MARKET.N_PAID] === mk[MARKET.N_BETS] && mk[MARKET.STATUS] === MSTATUS.SETTLED) {
      const dust = mk.readBigUInt64LE(MARKET.POOL) - mk.readBigUInt64LE(MARKET.PAID_TOTAL);
      mk.writeBigUInt64LE(mk.readBigUInt64LE(MARKET.VAULT) + (dust > 0n ? dust : 0n), MARKET.VAULT);
      mk[MARKET.STATUS] = MSTATUS.PAID;
    }
    return { cu: 40_000 + 15_000 * (r.length - 2) };
  }

  /** econ.rs `op_buy_drop` + `buy_drop` */
  private buyDrop(signer: K, r: K[], kind: number, now: number): R {
    const c = this.h.get(r[0]?.key ?? ""), dq = this.h.get(r[1]?.key ?? ""), a = this.h.get(r[2]?.key ?? ""), w = this.h.get(r[3]?.key ?? "");
    if (!c || !dq || !a || !w) return { err: ERR.BadArenaState, cu: 5_000 };
    if (a.data[ARENA.STATUS] !== ARENA_STATUS.RUNNING) return { err: ERR.DropClosed, cu: 8_000 };
    if (a.data[ARENA.GATE_MODE] === 1 && a.data[ARENA.OVER] !== 0) return { err: ERR.DropClosed, cu: 8_000 }; // CP-07 (c): no advance can follow
    if (new PublicKey(dq.data.subarray(DQ.ARENA, DQ.ARENA + 32)).toBase58() !== r[2].key) return { err: ERR.BadArenaState, cu: 8_000 };
    if (!dq.data.subarray(DQ.MATCH, DQ.MATCH + 32).equals(a.data.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32))) return { err: ERR.DropClosed, cu: 8_000 };
    const wallet = c.data.subarray(CHIPS.WALLET, CHIPS.WALLET + 32);
    if (r[0].key !== this.e.chips(new PublicKey(wallet)).toBase58()) return { err: ERR.Unauthorized, cu: 5_000 };
    const se = this.actsFor(signer, wallet, r[4], Math.floor(now / 1000)); if (se) return { err: se, cu: 8_000 };
    if (kind < 1 || kind > 4) return { err: ERR.InvalidDrop, cu: 10_000 };
    if (w.data[WORLD.ROUND] !== 4 || w.data[WORLD.ROUND_PHASE] !== RP.RUSH) return { err: ERR.DropClosed, cu: 10_000 };
    const count = dq.data[DQ.COUNT], tick = w.data.readUInt32LE(WORLD.TICK);
    if (count >= DROP.MAX_PER_ROUND) return { err: ERR.DropCap, cu: 10_000 };
    if (count > 0 && tick < dq.data.readUInt32LE(DQ.LAST_TICK) + DROP.COOLDOWN_TICKS) return { err: ERR.DropCooldown, cu: 10_000 };
    // drops::on_sale(k, t30): t30 = ticks since the Final's RUSH tick; Sweeper Rush from t30 600
    const rt = this.st.plan.get(r[2].key)?.rushTick;
    const t30 = rt == null ? -1 : tick - rt;
    if (!(kind === 4 ? t30 >= 600 : t30 >= 0)) return { err: ERR.DropClosed, cu: 10_000 };
    const price = BigInt(DROP.PRICE_RUSH[kind]) * ONE_RUSH;
    const bal = c.data.readBigUInt64LE(CHIPS.BALANCE);
    if (bal < price) return { err: ERR.InsufficientChips, cu: 10_000 };
    const o = DQ.BUYS + DQ.BUY * count;
    Buffer.from(wallet).copy(dq.data, o); dq.data.writeUInt32LE(tick, o + 32); dq.data[o + 36] = kind;
    dq.data[DQ.COUNT] = count + 1;
    dq.data.writeUInt32LE(tick, DQ.LAST_TICK);
    dq.data.writeBigUInt64LE(dq.data.readBigUInt64LE(DQ.POT) + price, DQ.POT);
    dq.data.writeBigUInt64LE(dq.data.readBigUInt64LE(DQ.SPENT) + price, DQ.SPENT);
    c.data.writeBigUInt64LE(bal - price, CHIPS.BALANCE);
    c.data.writeBigUInt64LE(c.data.readBigUInt64LE(CHIPS.SPENT) + price, CHIPS.SPENT);
    c.data.writeUInt32LE(c.data.readUInt32LE(CHIPS.DROPS_N) + 1, CHIPS.DROPS_N);
    return { cu: 25_000 };
  }

  /** `mint_rewards` (Solana, permissionless), the W3c vault item only: what = 13, owner = ["vault", arena] */
  private mintRewards(r: K[], what: number): R {
    const m = this.h.get(r[0]?.key ?? "");
    if (!m || what !== 13) return { err: ERR.NothingToMint, cu: 5_000 };
    if (m.owner !== this.program) return { err: 3007, cu: 5_000 }; // a delegated Match: Anchor's owner check (AccountOwnedByWrongProgram)
    if (!(m.data[MATCH.EXT + 2] & XFLAG.VAULT) || m.data[RECEIPT_FLAGS] & RFLAG.CROWN_MINTED) return { err: ERR.NothingToMint, cu: 8_000 };
    const vault = this.h.pdas.vault(new PublicKey(m.data.subarray(MATCH.EXT + 4, MATCH.EXT + 36)));
    if (r[1]?.key !== this.h.pdas.crown(new PublicKey(r[0].key)).toBase58() || r[2]?.key !== vault.toBase58()) return { err: ERR.Unauthorized, cu: 8_000 };
    if (!this.treasuryOk()) return { err: "InsufficientFundsForRent", cu: 60_000 }; // Core create_v1 cannot fund the asset
    this.mintCrown(m.data, this.h.pdas.crown(new PublicKey(r[0].key)), "retry");
    return { cu: 82_000 };
  }
  /** the treasury holds enough for a Crown asset (program: 10,000,000 lamports) */
  treasuryOk() { return (this.h.lamports.get(this.h.pdas.treasury().toBase58()) ?? 0) >= 10_000_000; }
  /** item 13: the Crown asset to the vault (receipt.crown, CROWN_MINTED); `by` for the tests */
  mintCrown(m: Buffer, asset: PublicKey, by: "action" | "retry") {
    if (!(m[MATCH.EXT + 2] & XFLAG.VAULT) || m[RECEIPT_FLAGS] & RFLAG.CROWN_MINTED) return;
    m[RECEIPT_FLAGS] |= RFLAG.CROWN_MINTED;
    asset.toBuffer().copy(m, MATCH.RECEIPT_CROWN);
    this.crowns.push({ asset: asset.toBase58(), by });
  }
  /** every vault Crown minted (tests) */
  readonly crowns: { asset: string; by: string }[] = [];

  /** econ.rs `write_receipt` (markets part): every market of this match PAID, then WRITTEN | MARKETS */
  private writeReceipt(r: K[]): R {
    const m = this.h.get(r[0]?.key ?? ""), a = this.h.get(r[1]?.key ?? ""), w = this.h.get(r[2]?.key ?? ""), dq = this.h.get(r[3]?.key ?? "");
    if (!m || !a || !w || !dq || !r[0].w) return { err: ERR.BadArenaState, cu: 5_000 };
    if (new PublicKey(w.data.subarray(WORLD.ARENA, WORLD.ARENA + 32)).toBase58() !== r[1].key || new PublicKey(dq.data.subarray(DQ.ARENA, DQ.ARENA + 32)).toBase58() !== r[1].key) return { err: ERR.BadArenaState, cu: 5_000 };
    if (r.length < 4 + MARKETS + 5) return { err: ERR.InvalidSlot, cu: 5_000 };
    if (m.data[MATCH.STATUS] !== MS.COMPLETED && m.data[MATCH.STATUS] !== MS.ABORTED) return { err: ERR.InvalidStatus, cu: 8_000 };
    if (!a.data.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32).equals(new PublicKey(r[0].key).toBuffer())) return { err: ERR.BadArenaState, cu: 8_000 };
    for (let k = 0; k < MARKETS; k++) {
      if (r[4 + k].key !== this.e.market(a.data[ARENA.ID], k).toBase58()) return { err: ERR.InvalidSlot, cu: 8_000 };
      const x = this.h.get(r[4 + k].key)!.data;
      if (new PublicKey(x.subarray(MARKET.MATCH, MARKET.MATCH + 32)).toBase58() === r[0].key && x[MARKET.STATUS] !== MSTATUS.PAID) return { err: ERR.ReceiptNotReady, cu: 20_000 };
    }
    for (let k = 0; k < 5; k++) if (!a.data.subarray(ARENA.MAPS + 32 * k, ARENA.MAPS + 32 * k + 32).equals(new PublicKey(r[4 + MARKETS + k].key).toBuffer())) return { err: ERR.BadMap, cu: 20_000 };
    if (dq.data.subarray(DQ.MATCH, DQ.MATCH + 32).equals(new PublicKey(r[0].key).toBuffer())) {
      const n = Math.min(dq.data[DQ.COUNT], 8);
      let spent = 0n;
      for (let i = 0; i < n; i++) spent += BigInt(DROP.PRICE_RUSH[Math.min(dq.data[DQ.BUYS + DQ.BUY * i + 36], 4)]) * ONE_RUSH;
      m.data[RECEIPT_FLAGS + 8] = dq.data[DQ.COUNT];
      m.data.writeBigUInt64LE(spent, RECEIPT_FLAGS + 9);
    }
    m.data[RECEIPT_FLAGS] |= RFLAG_WRITTEN | 8;
    const ch = m.data[MATCH.CHAMPION];
    if (ch < 12 && ((a.data.readUInt16LE(ARENA.HUMAN_MASK) >> ch) & 1) === 0) m.data[RECEIPT_FLAGS] |= RFLAG.NO_CROWN;
    // W3c `vault::on_receipt`: copy the claim keys; a Completed match whose champion is an agent seat with a claim key
    // and a non-zero id16 owes its Crown to the ArenaVault (VAULT, NO_CROWN cleared)
    a.data.copy(m.data, MATCH.RECEIPT_WALLETS, ARENA.WALLETS, ARENA.WALLETS + 32 * 12); // receipt.wallets on every write_receipt
    if (m.data[MATCH.EXT + 2] & XFLAG.GATED) {
      // vault::on_receipt writes the extension's agent_mask + arena
      m.data.writeUInt16LE(a.data.readUInt16LE(ARENA.AGENT_MASK), MATCH.EXT); Buffer.from(new PublicKey(r[1].key).toBuffer()).copy(m.data, MATCH.EXT + 4);
      const agent = m.data.readUInt16LE(MATCH.EXT);
      const key = m.data.subarray(MATCH.RECEIPT_WALLETS + 32 * ch, MATCH.RECEIPT_WALLETS + 32 * ch + 32), id16 = m.data.subarray(MATCH.EXT + 36 + 16 * ch, MATCH.EXT + 52 + 16 * ch);
      if (m.data[MATCH.STATUS] === MS.COMPLETED && ch < 12 && (agent >> ch) & 1 && key.some((x) => x) && id16.some((x) => x)) {
        m.data[MATCH.EXT + 2] |= XFLAG.VAULT;
        m.data[RECEIPT_FLAGS] &= ~RFLAG.NO_CROWN;
      }
    }
    return { cu: 120_000 };
  }
}
