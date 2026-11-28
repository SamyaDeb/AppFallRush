// The bridge: gateway jobs (services/arena-gateway/schema/bridge-api.md v1.1) → Arena program transactions
// (program-gated.md v1.1, v1.2 seams), resumable from the chain. One `MatchCtx` per match, one match per Arena account
// (the pool), one poller per arena. Behavioural template: the gateway's reference bridge (`src/chain/refbridge.rs` over
// `mock.rs`), tools/arena-w3/run-gated.ts (instructions, crank to the gate, abort) and tools/keeper/daemon.ts
// `driveMatch` (resume from chain).
import { Keypair, PublicKey } from "@solana/web3.js";
import { createHash } from "node:crypto";
import { Crowd } from "./crowd.ts";
import { Coalescer, type BatchItem, type BatchStats, type Verdict } from "./batch.ts";
import { JobError, badRequest, named, parseTxErr, programError, transport, unknownMatch, type TxFailure } from "./errors.ts";
import type { EventSink } from "./events.ts";
import { ARENA_PROGRAM_ID, DELEGATION_PROGRAM, Pdas, ProgramIx, arenaKeys, commitment, cuLimit, type ArenaKeys, type ProgramVersion } from "./ix.ts";
import { BUDGETS, CRANK_CU, Ladder } from "./ladder.ts";
import { ARENA_STATUS, DIRECTOR, MATCH, N, RFLAG, XFLAG, decodeArena, decodeMatch, dropKinds, maskBits, progressKey, ringRec, type ArenaView } from "./layout.ts";
import { Poller, type Snap } from "./poller.ts";
import { Rpc, RpcError, withRetry } from "./rpc.ts";
import type { SeatKeys } from "./seats.ts";
import { Lane, Lanes, type Outcome } from "./sender.ts";
import { b58, hexN, key32, sleep, unb58, type Logger } from "./util.ts";
import { InFlight, type Wal } from "./wal.ts";

export interface BridgeConfig {
  version: ProgramVersion;
  program: PublicKey;
  arenaIds: number[];
  validator: PublicKey;
  vrfQueue: PublicKey;
  /** hold a create request this long, then 503 (the retry with the same key joins the running create) */
  createHoldMs: number;
  /** a reveal waits at most this long for in-flight commits of its beat to settle before RevealNotOpen */
  revealHoldMs: number;
  lingerMs: number;
  commitsPerTx: number;
  revealsPerTx: number;
  crankGapMs: number;
  pollMs: number;
  stuckConfirm1000: number;
  vrfTimeoutMs: number;
  /** a create that failed and was not retried successfully within this long is aborted (lobby TTL, CP-05) */
  createTtlMs: number;
  /** review M3: finalize_match_action attempts before the plain finalize_match fallback */
  actionAttempts: number;
  /** review M4: wait after the Match is back on Solana before the vault Crown retry (the action may still mint) */
  crownWaitMs: number;
  crownBackoffMaxMs: number;
  /** review H2: alert when the treasury (it pays the Crown asset) holds less (lamports) */
  treasuryMin: number;
  /** R5 B5: alert when an undelegation has not completed after this long */
  undelegationAlertMs: number;
  /** wait between owner reads while an undelegation is under way (one attempt = 240 reads) */
  ownerPollMs: number;
  /** the W3c build (cp/e-settle): join_agent(slot, wallet, callsign) + the Match account. Off for v1.1 / v1.2-P. */
  w3c: boolean;
  /** `seed` in create is honoured (emulator / local only) */
  allowSeed: boolean;
  onSeed?: (seed: Buffer) => void;
  /** Track F (markets.md §9): open the 5 markets per match, settle / refund them before finalize, report drops */
  markets: boolean;
  /** [AKASH] a pre-start hold after the markets opened, so Qualify(1) / early Champion bets have a window (default 0) */
  betHoldMs: number;
  /** fee-vault commits of the 5 Markets + DropQueue after each match (p6 COMMIT_ECON a = 1), and the DropQueue top-up */
  econCommit: boolean;
  topup: boolean;
  /** W5 R-9: failed DropQueue top-ups of one match before it is skipped (ALERT_dropq_topup_failed) */
  topupAttempts: number;
  /** an econ step whose Match reads absent on both chains is abandoned only if a second read this much later agrees */
  econAbandonConfirmMs: number;
}

export const CONFIG_DEFAULTS: Omit<BridgeConfig, "program" | "validator" | "vrfQueue"> = {
  version: "1.2", arenaIds: [5], createHoldMs: 25_000, revealHoldMs: 1_500, lingerMs: 30, commitsPerTx: 5, revealsPerTx: 12,
  crankGapMs: 12, pollMs: 150, stuckConfirm1000: 2, vrfTimeoutMs: 90_000, createTtlMs: 300_000, actionAttempts: 3, crownWaitMs: 2_000, crownBackoffMaxMs: 30_000, treasuryMin: 10_000_000, undelegationAlertMs: 300_000, ownerPollMs: 250, w3c: true, allowSeed: false,
  markets: true, betHoldMs: 0, econCommit: true, topup: true, topupAttempts: 3, econAbandonConfirmMs: 5_000,
};

export interface Deps {
  base: Rpc;
  er: Rpc;
  lanes: Lanes;
  baseLane: Lane;
  authority: Keypair;
  /** the rollup's genesis hash (b58): a WAL record of another chain (a reset local stack) is never resumed or waited for */
  genesis?: string;
  seats: SeatKeys;
  wal: Wal;
  events: EventSink;
  log: Logger;
}

/** `settled` / `aborted` are final and written only once the Match is back on Solana (finalized); everything else
 * is resumed. `markets_pending`: the Match has markets (MATCH_ECON) and is not finalized before they settle. */
type State = "creating" | "running" | "settling" | "markets_pending" | "aborting" | "finishing" | "settled" | "aborted";
const FINAL: State[] = ["settled", "aborted"];

export interface MatchCtx {
  m: PublicKey;
  mb: string;
  matchId: Buffer;
  keys: ArenaKeys;
  poller: Poller;
  agentMask: number;
  windowMs: number;
  finalAlive: number | null;
  state: State;
  createKey: string;
  seed: Buffer | null;
  coalescers: Map<string, Coalescer<{ tx: string }>>;
  info: Map<string, any>;
  inflightCommits: Map<number, number>;
  crank: Promise<void> | null;
  gateEmitted: number;
  settle: Promise<void> | null;
  ttl: NodeJS.Timeout | null;
  abortReason: string | null;
  abortedEmitted: boolean;
  abortTx: string | null;
  actionFails: number;
  /** R5 B5: a finalize landed (or answered 3007): wait for the undelegation, never re-send */
  undelegating: boolean;
  undelegatingSince: number;
  undelegationAlerted: boolean;
  crown: Promise<void> | null;
  seats: Map<number, { claimKey: Buffer | null; callsign: Buffer | null }>;
  /** Track F: DropQueue purchases already reported (DropBought), MarketsSettled pushed */
  dropsSeen: number;
  marketsSettledEmitted: boolean;
  stats: { batch: BatchStats; cranks: number; ladderDrops: number; lowestBudget: number; cuOuts: number[]; commits: Record<string, string> };
}

const ZERO = new PublicKey(new Uint8Array(32)).toBase58();
const isU32 = (x: number) => Number.isInteger(x) && x >= 0 && x <= 0xffffffff;

export class Bridge {
  readonly cfg: BridgeConfig;
  readonly d: Deps;
  readonly pdas: Pdas;
  readonly pix: ProgramIx;
  readonly crowd: Crowd;
  readonly matches = new Map<string, MatchCtx>();
  /** arena id → match (base58) holding the lease */
  readonly leases = new Map<number, string>();
  /** in-flight de-duplication by Idempotency-Key (the HTTP layer and the resume share it) */
  readonly inflight = new InFlight();
  /** set by stop(): background loops end (a killed process, in tests) */
  stopped = false;

  constructor(cfg: BridgeConfig, d: Deps) {
    this.cfg = cfg; this.d = d;
    this.pdas = new Pdas(cfg.program);
    this.pix = new ProgramIx(this.pdas, cfg.version, cfg.w3c);
    this.crowd = new Crowd(this);
  }

  ctxOf(mb: string): MatchCtx {
    const c = this.matches.get(mb);
    if (!c) throw unknownMatch();
    return c;
  }
  private running(mb: string, decision = false): MatchCtx {
    const c = this.ctxOf(mb);
    if (c.state === "creating") throw new JobError(503, { error: { name: "Transport", message: "the match is still being created" } });
    // review H2: no decision job while the match is being aborted (or after)
    if (decision && (c.state === "aborting" || c.state === "aborted" || c.abortReason)) throw named("MatchOver");
    return c;
  }

  // ================================================================== create
  /** Validates a create body; returns the normalized spec. */
  spec(body: any): { agentMask: number; windowMs: number; finalAlive: number | null; seed: Buffer | null; seats: Map<number, { claimKey: Buffer | null; callsign: Buffer | null }> } {
    const agentMask = Number(body?.agent_mask);
    if (!Number.isInteger(agentMask) || agentMask <= 0 || agentMask >> N) throw named("GateBadArg");
    const windowMs = body?.window_ms == null ? 10_000 : Number(body.window_ms);
    if (!Number.isInteger(windowMs) || windowMs < 0 || windowMs > 0xffffffff) throw named("GateBadArg");
    let finalAlive: number | null = null;
    if (body?.final_alive != null) {
      finalAlive = Number(body.final_alive);
      // `final_alive` mask → start_final([u8; 3]): exactly 3 slots below 12, ascending (proposed bridge-api v1.2 rule)
      if (!Number.isInteger(finalAlive) || finalAlive >> N || maskBits(finalAlive).length !== 3 || (finalAlive & ~agentMask) !== 0) throw named("GateBadArg");
    }
    // bridge-api v1.2 §2.0 `seats`: slot inside agent_mask, callsign 1-32 of [A-Za-z0-9_-] or null, a claim_key needs a
    // callsign. Used by the W3c join_agent only (v1.1 / v1.2-P take neither).
    const seats = new Map<number, { claimKey: Buffer | null; callsign: Buffer | null }>();
    if (body?.seats != null) {
      if (!Array.isArray(body.seats)) throw named("GateBadArg");
      for (const x of body.seats) {
        const slot = Number(x?.slot);
        if (!Number.isInteger(slot) || slot < 0 || slot >= N || !((agentMask >> slot) & 1) || seats.has(slot)) throw named("GateBadArg");
        const cs = x?.callsign == null ? null : String(x.callsign);
        if (cs !== null && !/^[A-Za-z0-9_-]{1,32}$/.test(cs)) throw named("GateBadArg");
        const ck = x?.claim_key == null ? null : key32(x.claim_key);
        if (x?.claim_key != null && !ck) throw named("GateBadArg");
        if (ck && cs === null) throw named("GateBadArg");
        seats.set(slot, { claimKey: ck, callsign: cs === null ? null : Buffer.from(cs) });
      }
    }
    const seed = body?.seed != null ? hexN(body.seed, 32) : null;
    if (body?.seed != null && !seed) throw badRequest("seed: 32 hex bytes");
    return { agentMask, windowMs, finalAlive, seed, seats };
  }

  /** Leases a free arena: no live match holds it, and on chain it is not RUNNING and its last Match is
   * Completed / Aborted and back on Solana (CP-05: free = chain only). */
  private async lease(mb: string): Promise<number> {
    for (const id of this.cfg.arenaIds) {
      const held = this.leases.get(id);
      if (held === mb) return id;
      if (held) continue;
      // review C1: reserve synchronously (before any await), then verify from the chain; release on failure
      this.leases.set(id, mb);
      let free = false;
      try { free = await this.freeOnChain(id, mb); } catch (e) { this.leases.delete(id); throw e; }
      if (free) return id;
      this.leases.delete(id);
    }
    throw new JobError(503, { error: { name: "Busy", message: "no free arena in the pool" } });
  }
  /** CP-05: free = chain only: not RUNNING, and its last Match Completed / Aborted and back on Solana. */
  private async freeOnChain(id: number, mb: string): Promise<boolean> {
    const arena = this.pdas.arena(id);
    const r = await withRetry(() => this.d.er.getMultipleAccounts([arena.toBase58()]));
    if (!r.value[0]) return false;
    const a = decodeArena(r.value[0].data);
    if (a.status === ARENA_STATUS.RUNNING) return false;
    const last = new PublicKey(a.matchAccount).toBase58();
    if (last === ZERO || last === mb) return true;
    const [e, b] = await Promise.all([withRetry(() => this.d.er.getMultipleAccounts([last])), withRetry(() => this.d.base.getMultipleAccounts([last]))]);
    const em = e.value[0] && e.value[0].data.length > 300 ? decodeMatch(e.value[0].data) : null;
    const bm = b.value[0];
    const finished = em ? em.status === "completed" || em.status === "aborted" : !!bm && ["completed", "aborted"].includes(decodeMatch(bm.data).status);
    const undelegated = !bm || bm.owner === this.cfg.program.toBase58();
    return finished && undelegated;
  }
  private release(c: MatchCtx) { if (this.leases.get(c.keys.id) === c.mb) this.leases.delete(c.keys.id); }

  private async arenaKeysOf(id: number): Promise<ArenaKeys> {
    const arena = this.pdas.arena(id);
    const r = await withRetry(() => this.d.er.getMultipleAccounts([arena.toBase58()]));
    if (!r.value[0]) throw transport(`arena ${id} does not exist on the rollup`);
    const a = decodeArena(r.value[0].data);
    return arenaKeys(this.pdas, id, a.maps.map((k) => new PublicKey(k)));
  }

  private newCtx(createKey: string, matchId: Buffer, keys: ArenaKeys, spec: { agentMask: number; windowMs: number; finalAlive: number | null }, state: State): MatchCtx {
    const m = this.pdas.match(matchId);
    const c: MatchCtx = {
      m, mb: m.toBase58(), matchId, keys, agentMask: spec.agentMask, windowMs: spec.windowMs, finalAlive: spec.finalAlive, state, createKey, seed: null,
      poller: new Poller(this.d.er, this.d.lanes.crank.clock, { arena: keys.arena, world: keys.world, match: m, drops: keys.drops, inputs: keys.inputs }, this.cfg.pollMs),
      coalescers: new Map(), info: new Map(), inflightCommits: new Map(), crank: null, gateEmitted: -1, settle: null, ttl: null, abortReason: null, abortedEmitted: false, abortTx: null, seats: new Map(), actionFails: 0, crown: null, undelegating: false, undelegatingSince: 0, undelegationAlerted: false, dropsSeen: 0, marketsSettledEmitted: false,
      stats: { batch: { batches: 0, txs: 0, singles: 0, settledLocally: 0, sizes: [] }, cranks: 0, ladderDrops: 0, lowestBudget: BUDGETS[0], cuOuts: [0, 0, 0, 0], commits: {} },
    };
    c.poller.onSnap = (s) => { this.observeAbort(c, s); if (this.cfg.markets) this.crowd.observeDrops(c, s); };
    this.matches.set(c.mb, c);
    this.leases.set(keys.id, c.mb);
    return c;
  }

  /** The create job. Idempotent by its key: the Match id is derived from it, every step is checked on chain first. */
  async create(key: string, body: any): Promise<Record<string, unknown>> {
    const spec = this.spec(body);
    const matchId = this.d.seats.matchId(key);
    const mb = this.pdas.match(matchId).toBase58();
    let c = this.matches.get(mb);
    // FIN-01: a create's seats (claim key / callsign per slot) are fixed by its first request (WAL, review H1); a
    // retry that differs (a changed house claim key across a restart) is refused, never joined with mixed keys
    const rec0 = this.d.wal.matches.get(mb);
    const was = c ? seatList(c.seats) : (rec0?.seats as SeatRec[] | undefined);
    if (was && !sameSeats(was, seatList(spec.seats))) throw new JobError(409, { error: { name: "SeatsMismatch", message: "the create's seats (claim_key / callsign) differ from the first request for this key" } });
    if (!c) {
      const rec = rec0;
      const id = rec ? Number(rec.arenaId) : await this.lease(mb);
      const keys = await this.arenaKeysOf(id);
      c = this.newCtx(key, matchId, keys, spec, "creating");
      c.seats = spec.seats;
      // review H1: the seats (claim key, callsign) are in the WAL, so a create resumed after a crash joins with them
      const seats = seatList(spec.seats);
      this.d.wal.match(mb, { genesis: this.d.genesis, key, arenaId: id, matchId: matchId.toString("hex"), agentMask: spec.agentMask, windowMs: spec.windowMs, finalAlive: spec.finalAlive, seats, state: "creating" });
    }
    if (spec.seed && this.cfg.allowSeed) this.cfg.onSeed?.(spec.seed);
    else if (spec.seed) this.d.log("seed_ignored", { m: mb, why: "seed is local / mock only; the chain's VRF deals" });
    if (FINAL.includes(c.state) || c.state === "aborting") throw named("MatchOver");
    try { await this.runCreate(c); }
    catch (e) { this.armCreateTtl(c); throw e; }
    return this.createResponse(c);
  }

  /** Lobby TTL (review M1): a create that failed and is not completed by a retry within `createTtlMs` is aborted
   * (abort_match + abort_arena in one transaction) and finalized, so its arena does not leak. */
  private armCreateTtl(c: MatchCtx) {
    if (c.ttl) return;
    c.ttl = setTimeout(() => {
      c.ttl = null;
      if (this.stopped || c.state !== "creating" || this.inflight.has(c.createKey)) { if (c.state === "creating" && !this.stopped) this.armCreateTtl(c); return; }
      void this.abort(c, "create_ttl", { beat: 0 });
    }, this.cfg.createTtlMs);
    c.ttl.unref?.();
  }

  private createResponse(c: MatchCtx) {
    const w = c.poller.snap?.world;
    return { arena: c.keys.arena.toBase58(), match: c.mb, world_account: c.keys.world.toBase58(), core_version: w?.coreVersion ?? 3, seed: c.seed ? c.seed.toString("hex") : null };
  }

  /** One lifecycle transaction (WAL `life:<m>:<what>`); also used by crowd.ts. With no lane given it goes to
   * `lifeLane(ixs)`: the authority lane when an instruction takes the authority as a writable signer, else the
   * decision lane. */
  async decide(c: MatchCtx, what: string, ixs: any[], signers: Keypair[] = [this.d.authority], lane: Lane = this.lifeLane(ixs)): Promise<string> {
    const o = await lane.exec(ixs, signers, (sig) => { this.d.wal.sig(`life:${c.mb}:${what}`, sig, what); c.stats.commits[what] = sig; });
    if (!o.ok) throw Object.assign(new Error(`${what}: ${JSON.stringify(o.err)}`), { outcome: o });
    this.d.log("tx", { m: c.mb, what, sig: o.sig });
    return o.sig;
  }

  /** R5 B1: the rollup refuses a writable account that is neither delegated nor the fee payer. Rollup instructions
   * that take the arena authority writable (request_deal, finalize_match(_action), econ / p6: open_markets, settle,
   * write_receipt, commit_econ) go on the authority lane (fee payer = the authority). The rest (open_lobby, set_gate,
   * join_agent, start_sim / start_final, end_sim, abort: authority read-only) stay on the decision lane: its payer
   * pays, and it fails over to the crank lane when down. */
  lifeLane(ixs: { keys?: { pubkey: PublicKey; isSigner: boolean; isWritable: boolean }[] }[]): Lane {
    const auth = this.d.authority.publicKey;
    const writable = ixs.some((ix) => ix.keys?.some((k) => k.isSigner && k.isWritable && k.pubkey.equals(auth)));
    return this.d.lanes.for(writable ? "auth" : "decide");
  }

  private async runCreate(c: MatchCtx) {
    const { authority } = this.d;
    const auth = authority.publicKey;
    const owner = async () => (await withRetry(() => this.d.base.getMultipleAccounts([c.mb]))).value[0];
    // 1. Solana: create + delegate (template: daemon.ts driveMatch step 1)
    let bo = await owner();
    if (!bo) {
      const roster = createHash("sha256").update("fallrush-arena-roster-v1").update(c.matchId).digest();
      await this.decide(c, "create_match", [this.pix.createMatch(auth, c.matchId, roster, N)], [authority], this.d.baseLane).catch((e) => this.tolerate(e, ["AccountAlreadyInUse"]));
      for (let i = 0; i < 120 && !(bo = await owner()); i++) await sleep(250);
      if (!bo) throw transport("create_match did not land");
    }
    if (bo.owner === this.cfg.program.toBase58() && decodeMatch(bo.data).status === "created") {
      await this.decide(c, "delegate_match", [this.pix.delegateMatch(auth, c.matchId, this.cfg.validator)], [authority], this.d.baseLane);
      for (let i = 0; i < 120 && (await owner())?.owner !== DELEGATION_PROGRAM.toBase58(); i++) await sleep(250);
    }
    // 2. rollup: the arena points at this match; deal; gate; seats; start
    let s = await c.poller.fresh();
    for (let i = 0; i < 120 && !s.match; i++) { await sleep(250); s = await c.poller.fresh(); }
    if (!s.match) throw transport("the Match is not on the rollup yet");
    if (b58(s.arena!.matchAccount) !== c.mb) {
      if (s.arena!.status === ARENA_STATUS.RUNNING) throw new JobError(503, { error: { name: "Busy", message: `arena ${c.keys.id} is running another match` } });
      await this.decide(c, "open_lobby", [this.pix.openLobby(auth, c.keys, c.m)]); // all 12 InputBufs (rings zeroed)
      s = await c.poller.fresh();
    }
    // Track F: the match's markets, before the deal / start (Qualify(1) is open only before the start)
    if (this.cfg.markets && (await this.crowd.open(c))) s = await c.poller.fresh();
    if (s.match!.status === "created") { await this.decide(c, "request_deal", [this.pix.requestDeal(auth, c.m, this.cfg.vrfQueue)]); s = await c.poller.fresh(); }
    if (s.match!.status === "dealing") {
      const dealt = await c.poller.until((x) => !!x.match && x.match.status !== "dealing", this.cfg.vrfTimeoutMs);
      if (!dealt) { void this.abort(c, "vrf_timeout", { beat: 0 }); throw transport("the VRF callback did not arrive"); }
      s = dealt;
    }
    const a = s.arena!;
    if (a.status === ARENA_STATUS.LOBBY) {
      const slotMs = a.slotMs || 50, windowSlots = Math.ceil((c.windowMs || 10_000) / slotMs);
      if (a.gateMode !== 1 || a.windowSlots !== windowSlots) { await this.decide(c, "set_gate", [this.pix.setGate(auth, c.keys, 1, c.windowMs)]); s = await c.poller.fresh(); }
      const todo = maskBits(c.agentMask & ~s.arena!.agentMask);
      for (let i = 0; i < todo.length; i += 4) {
        const part = todo.slice(i, i + 4);
        // no session token for agent seats (CP-03); the seat key is also the claim wallet until bridge-api v1.2 `seats`
        await this.decide(c, `join_agent:${part.join(",")}`, part.map((slot) => { const k = this.d.seats.seat(c.keys.arena.toBytes(), c.m.toBytes(), slot).publicKey; const st = c.seats.get(slot); return this.cfg.w3c ? this.pix.joinAgent(auth, c.keys, slot, k, new PublicKey(st?.claimKey ?? new Uint8Array(32)), c.m, st?.callsign ?? Buffer.from(`seat-${slot}`)) : this.pix.joinAgent(auth, c.keys, slot, k, k, c.m); }));
      }
      const fin = c.finalAlive != null ? (maskBits(c.finalAlive) as [number, number, number]) : null;
      if (this.cfg.markets && this.cfg.betHoldMs > 0) await sleep(this.cfg.betHoldMs); // [AKASH] pre-start bet window
      await this.decide(c, fin ? "start_final" : "start_sim", [cuLimit(1_400_000), fin ? this.pix.startFinal(auth, c.keys, c.m, fin) : this.pix.startSim(auth, c.keys, c.m)]);
    }
    s = (await c.poller.until((x) => x.arena?.status === ARENA_STATUS.RUNNING && x.arena.gateMode === 1, 30_000)) ?? (() => { throw transport("start did not land"); })();
    c.seed = Buffer.from(s.match!.vrfSeed);
    c.state = "running";
    if (c.ttl) { clearTimeout(c.ttl); c.ttl = null; }
    this.d.wal.match(c.mb, { state: "running", seed: c.seed.toString("hex") });
    this.d.events.push(c.mb, { kind: "GatedStart", m: this.wm(c), agent_mask: c.agentMask, core_version: s.world?.coreVersion ?? 3, seed: c.seed.toString("hex") });
    this.d.log("match_started", { m: c.mb, arena: c.keys.id, beat: s.arena!.beat });
    if (!s.arena!.gateReached) this.startCrank(c, s.arena!.beat - 1);
  }

  private tolerate(e: any, names: string[]) {
    const s = JSON.stringify(e?.outcome?.err ?? "");
    if (!names.some((n) => s.includes(n))) throw e;
  }

  wm(c: MatchCtx) { return { arena: c.keys.arena.toBase58(), match: c.mb }; }

  /** A verdict from the latest poll when it says "send"; any refusal is confirmed on a fresh read first (a stale
   * snapshot must never refuse a job: 4xx is not retried by the gateway). */
  private async verdict<V>(c: MatchCtx, f: (s: Snap) => V, isSend: (v: V) => boolean): Promise<V> {
    const last = c.poller.snap;
    if (last && Date.now() - last.at < this.cfg.pollMs) { const v = f(last); if (isSend(v)) return v; }
    return f(await c.poller.fresh());
  }

  // ================================================================== commit / reveal (batched)
  /** Marker: the job's own instruction is already on chain (ring record); `landedSig` finds its signature. */
  private static RING = "\u0000ring";
  /** The WAL signature of `key` that landed without error (review H1: not simply the newest). Transport if the
   * statuses cannot be read (review M5: never a refusal). */
  private async landedSig(key: string): Promise<string> {
    const sigs = (this.d.wal.jobs.get(key)?.sigs ?? []).map((x) => x.sig);
    if (!sigs.length) return "";
    let st;
    try { st = await withRetry(() => this.d.er.getSignatureStatuses(sigs)); } catch { throw transport("signature statuses unavailable"); }
    const i = st.findIndex((x) => x && !x.err);
    return i >= 0 ? sigs[i] : sigs[sigs.length - 1];
  }
  private async fixTx<V extends Verdict<{ tx: string }> | "closed">(key: string, v: V): Promise<V> {
    if (typeof v === "object" && "result" in v && v.result.tx === Bridge.RING) return { result: { tx: await this.landedSig(key) } } as V;
    return v;
  }

  private gateCheck(c: MatchCtx, a: ArenaView | null): JobError | null {
    if (!a || b58(a.matchAccount) !== c.mb) return named("MatchOver"); // the arena moved on to another match
    if (this.cfg.version === "1.2" && a.over) return named("MatchOver");
    if (a.gateMode !== 1 || a.status !== ARENA_STATUS.RUNNING) return named("GateOff");
    return null;
  }

  /** Commit verdict from a snapshot (also the pre-batch re-read). */
  private commitVerdict(c: MatchCtx, s: Snap, key: string): Verdict<{ tx: string }> {
    const j = c.info.get(key);
    const rec = s.inputs[j.slot] ? ringRec(s.inputs[j.slot]!, j.beat) : null;
    if (rec) {
      if (Buffer.from(rec.commit).equals(j.commit)) return { result: { tx: Bridge.RING } }; // landed (lost response / restart)
      this.d.log("ALERT_commit_mismatch", { m: c.mb, beat: j.beat, slot: j.slot });
      // bridge-api v1.2 (442c147): `existing` = the ring's commitment, so a gateway that lost its write-ahead file recovers
      return { error: new JobError(409, { error: { name: "CommitMismatch", existing: Buffer.from(rec.commit).toString("hex"), message: "the seat's ring holds another commitment for this beat" } }) };
    }
    const g = this.gateCheck(c, s.arena); if (g) return { error: g };
    const a = s.arena!;
    if (j.beat !== a.beat) return { error: named("WrongBeat", a.beat) };
    if (!((a.elig >> j.slot) & 1)) return { error: named("SlotOut") };
    if (s.slot >= a.deadlineSlot) return { error: named("CommitClosed") };
    return { send: true };
  }

  private revealVerdict(c: MatchCtx, s: Snap, key: string): Verdict<{ tx: string }> | "closed" {
    const j = c.info.get(key);
    const rec = s.inputs[j.slot] ? ringRec(s.inputs[j.slot]!, j.beat) : null;
    if (rec && rec.state === 2) return rec.code === j.code && rec.arg === j.arg ? { result: { tx: Bridge.RING } } : { error: named("AlreadyRevealed") };
    const g = this.gateCheck(c, s.arena); if (g) return { error: g };
    const a = s.arena!;
    if (j.beat !== a.beat) return { error: named("WrongBeat", a.beat) };
    if (!rec) return { error: named("NoCommit") };
    if (!commitment(c.keys.arena.toBytes(), c.m.toBytes(), j.slot, j.beat, j.code, j.arg, j.salt).equals(Buffer.from(rec.commit))) return { error: named("BadRevealHash") };
    if ((a.commitMask & a.elig) !== a.elig && s.slot < a.deadlineSlot) return "closed";
    return { send: true };
  }

  private coalescer(c: MatchCtx, beat: number, kind: "commit" | "reveal"): Coalescer<{ tx: string }> {
    const id = `${beat}:${kind}`;
    let q = c.coalescers.get(id);
    if (q) return q;
    const verdict = (s: Snap, it: BatchItem<{ tx: string }>) => {
      if (kind === "commit") return this.commitVerdict(c, s, it.key);
      const v = this.revealVerdict(c, s, it.key);
      return v === "closed" ? { error: named("RevealNotOpen") } : v;
    };
    q = new Coalescer<{ tx: string }>(() => this.d.lanes.for("decide"), {
      settle: async (items) => { const s = await c.poller.fresh(); return Promise.all(items.map((it) => this.fixTx(it.key, verdict(s, it)))); },
      onSigned: (items, sig) => items.forEach((it) => this.d.wal.sig(it.key, sig, kind)),
      ok: (_it, sig) => ({ tx: sig }),
      onFailure: async (it, f) => this.failureVerdict(c, it, f, kind),
    }, kind === "commit" ? this.cfg.commitsPerTx : this.cfg.revealsPerTx, this.cfg.lingerMs, c.stats.batch);
    c.coalescers.set(id, q);
    for (const k of c.coalescers.keys()) if (Number(k.split(":")[0]) < beat - 2) c.coalescers.delete(k);
    return q;
  }

  private async failureVerdict(c: MatchCtx, it: BatchItem<{ tx: string }>, f: TxFailure, kind: "commit" | "reveal"): Promise<Verdict<{ tx: string }>> {
    if (f.custom === null) return { error: transport(`${kind} did not land: ${JSON.stringify(f.raw)}`) };
    const s = await c.poller.fresh();
    // the program refused: re-read to answer exactly (a landed duplicate is a success; WrongBeat carries Arena.beat)
    if (f.custom === 6104 || f.custom === 6109) {
      const v = kind === "commit" ? this.commitVerdict(c, s, it.key) : this.revealVerdict(c, s, it.key);
      if (v !== "closed" && !("send" in v)) return this.fixTx(it.key, v) as Promise<Verdict<{ tx: string }>>;
    }
    if (f.custom === 6101) return { error: named("WrongBeat", s.arena?.beat ?? 0) };
    return { error: programError(f.custom) };
  }

  async commit(mb: string, key: string, body: any): Promise<{ tx: string }> {
    const c = this.running(mb, true);
    const beat = Number(body?.beat), slot = Number(body?.slot);
    if (!isU32(beat)) throw badRequest("beat: u32");
    if (!Number.isInteger(slot) || slot < 0) throw badRequest("slot");
    if (slot >= N) throw named("SlotOut"); // local check: no InputBuf for it
    const commit = hexN(body?.commit, 32);
    if (!commit) throw badRequest("commit: 32 hex bytes");
    c.info.set(key, { beat, slot, commit });
    c.inflightCommits.set(beat, (c.inflightCommits.get(beat) ?? 0) + 1);
    try {
      const v = await this.fixTx(key, await this.verdict(c, (s) => this.commitVerdict(c, s, key), (x) => "send" in x));
      if ("result" in v) return v.result;
      if ("error" in v) throw v.error;
      const seat = this.d.seats.seat(c.keys.arena.toBytes(), c.m.toBytes(), slot);
      const r = await this.coalescer(c, beat, "commit").add(key, slot, () => this.pix.commitIntent(seat.publicKey, c.keys, slot, beat, commit), [seat]);
      this.d.events.push(mb, { kind: "IntentCommitted", m: this.wm(c), beat, slot, commit: commit.toString("hex"), tx: r.tx });
      return r;
    } finally {
      c.inflightCommits.set(beat, (c.inflightCommits.get(beat) ?? 1) - 1);
      c.info.delete(key);
    }
  }

  async reveal(mb: string, key: string, body: any): Promise<{ tx: string }> {
    const c = this.running(mb, true);
    const beat = Number(body?.beat), slot = Number(body?.slot), code = Number(body?.code), arg = Number(body?.arg);
    if (!isU32(beat)) throw badRequest("beat: u32");
    if (!Number.isInteger(slot) || slot < 0) throw badRequest("slot");
    if (slot >= N) throw named("SlotOut");
    if (!Number.isInteger(code) || code < 0 || code > 255 || !Number.isInteger(arg) || arg < -128 || arg > 127) throw badRequest("code / arg");
    const salt = hexN(body?.salt, 16);
    if (!salt) throw badRequest("salt: 16 hex bytes");
    c.info.set(key, { beat, slot, code, arg, salt });
    try {
      // held only while commits of this beat are in flight (CP ruling), then RevealNotOpen if the window is still shut
      const t0 = Date.now();
      let v = await this.verdict(c, (s) => this.revealVerdict(c, s, key), (x) => x !== "closed" && "send" in x);
      while (v === "closed" && (c.inflightCommits.get(beat) ?? 0) > 0 && Date.now() - t0 < this.cfg.revealHoldMs) {
        await sleep(10);
        if ((c.inflightCommits.get(beat) ?? 0) === 0) v = this.revealVerdict(c, await c.poller.fresh(), key);
      }
      if (v === "closed") throw named("RevealNotOpen");
      v = await this.fixTx(key, v);
      if ("result" in v) return v.result;
      if ("error" in v) throw v.error;
      const r = await this.coalescer(c, beat, "reveal").add(key, slot, (payer) => this.pix.revealIntent(payer, c.keys, slot, beat, code, arg, salt), []);
      this.d.events.push(mb, { kind: "IntentRevealed", m: this.wm(c), beat, slot, code, arg, tx: r.tx });
      return r;
    } finally { c.info.delete(key); }
  }

  // ================================================================== advance + crank to the gate
  async advance(mb: string, key: string, body: any): Promise<{ tx: string }> {
    const c = this.running(mb, true);
    const beat = Number(body?.beat);
    if (!isU32(beat)) throw badRequest("beat: u32");
    const own = this.d.wal.jobs.get(key)?.sigs ?? [];
    let s = own.length ? await c.poller.fresh() : (c.poller.snap && Date.now() - c.poller.snap.at < this.cfg.pollMs ? c.poller.snap : await c.poller.fresh());
    // recovery: our own advance of this beat landed before a crash / lost response
    if (own.length && s.arena && s.arena.beat > beat) {
      let st;
      try { st = await withRetry(() => this.d.er.getSignatureStatuses(own.map((x) => x.sig))); } catch { throw transport("signature statuses unavailable: retry"); }
      const hit = st.findIndex((x) => x && !x.err);
      if (hit >= 0) { if (!s.arena.gateReached) this.startCrank(c, beat); return { tx: own[hit].sig }; }
    }
    const pre = (x: Snap): JobError | null => {
      const g = this.gateCheck(c, x.arena); if (g) return g;
      if (beat !== x.arena!.beat) return named("WrongBeat", x.arena!.beat);
      if (!x.arena!.gateReached || x.world?.partPending) return named("GateNotReached");
      if ((x.world?.phase ?? 0) >= DIRECTOR.DONE) return named("MatchOver");
      return null;
    };
    if (pre(s)) { s = await c.poller.fresh(); const e = pre(s); if (e) throw e; }
    const a = s.arena;
    const startTick = a!.gateTick;
    const lane = this.d.lanes.for("decide");
    const o = await lane.exec([this.pix.advanceBeat(lane.payer.publicKey, c.keys, beat)], [], (sig) => this.d.wal.sig(key, sig, "advance"), { preflight: true });
    if (!o.ok) {
      if (o.sig === "") throw transport("advance did not land");
      const f = parseTxErr(o.err);
      if (f.custom === null) throw transport(`advance failed: ${JSON.stringify(o.err)}`);
      s = await c.poller.fresh();
      if (f.custom === 6101) throw named("WrongBeat", s.arena?.beat ?? 0);
      throw programError(f.custom);
    }
    s = await c.poller.fresh();
    const b = s.arena!;
    this.d.events.push(mb, {
      kind: "BeatAdvanced", m: this.wm(c), beat, start_tick: startTick, live_mask: b.live, auto_mask: b.auto, intents: Buffer.from(b.curIntents).toString("hex"),
      drop_cut: b.dropCut, deadline_slot: b.deadlineSlot, tx: o.sig,
    });
    this.startCrank(c, beat);
    return { tx: o.sig };
  }

  /** Cranks beat `beat` to its gate on the crank lane (background; one loop per match). */
  startCrank(c: MatchCtx, beat: number) {
    if (c.crank) return;
    c.crank = this.crankToGate(c, beat).catch((e) => this.d.log("crank_error", { m: c.mb, err: String(e?.message ?? e).slice(0, 300) })).finally(() => { c.crank = null; });
  }

  private gateOf(s: Snap, beat: number) { return !!s.arena && s.arena.beat > beat && s.arena.gateReached && s.world?.partPending === 0; }

  private async crankToGate(c: MatchCtx, beat0: number) {
    let beat = beat0;
    c.poller.start();
    let s = c.poller.snap ?? (await c.poller.fresh());
    const ladder = new Ladder(s.world ? progressKey(s.world) : "", this.cfg.stuckConfirm1000);
    const sent: { sig: string; level: number; key: string; at: number }[] = [];
    const seen = new Set<string>(); // a signature is evidence once (a byte-identical resend is not a second crank)
    let nonce = 0, lastSend = 0, lastCheck = 0, seq = 0;
    const fire = async () => {
      const lane = this.d.lanes.for("crank");
      try {
        const sig = await lane.fire([cuLimit(CRANK_CU), this.pix.crank(c.keys, c.m, ladder.budget(nonce++))]);
        if (!seen.has(sig)) { seen.add(sig); sent.push({ sig, level: ladder.level, key: ladder.key, at: Date.now() }); }
        if (seen.size > 20_000) seen.clear();
        c.stats.cranks++;
      } catch (e) { if (!(e instanceof RpcError)) throw e; await sleep(50); }
      lastSend = Date.now();
    };
    for (;;) {
      if (this.stopped) return;
      s = c.poller.snap ?? s;
      if (s.seq !== seq) {
        seq = s.seq;
        // a watchdog advanced a later beat (anyone may after the deadline): crank that one
        if (s.arena && !s.arena.gateReached && s.arena.beat - 1 > beat) beat = s.arena.beat - 1;
        if (this.gateOf(s, beat)) break;
        if (s.match?.status === "aborted" || (s.arena && s.arena.status !== ARENA_STATUS.RUNNING)) { this.observeAbort(c, s); return; }
        if (s.world && ladder.progress(progressKey(s.world))) { /* back to 6000 */ }
      }
      const now = Date.now();
      if (now - lastSend >= this.cfg.crankGapMs) await fire();
      if (now - lastCheck >= 60 && sent.length) {
        lastCheck = now;
        const batch = sent.filter((x) => now - x.at > 30).slice(0, 200);
        if (batch.length) {
          let st: (import("./rpc.ts").SigStatus | null)[] = [];
          try { st = await this.d.er.getSignatureStatuses(batch.map((x) => x.sig)); } catch (e) { if (!(e instanceof RpcError)) throw e; }
          for (let i = 0; i < st.length; i++) {
            const x = batch[i], r = st[i];
            if (!r) { if (now - x.at > 10_000) sent.splice(sent.indexOf(x), 1); continue; } // never landed: no evidence
            sent.splice(sent.indexOf(x), 1);
            const cuOut = JSON.stringify(r.err ?? "").includes("ComputationalBudgetExceeded");
            const v = ladder.landed(x.level, x.key, cuOut);
            if (v === "down") { c.stats.ladderDrops++; c.stats.lowestBudget = Math.min(c.stats.lowestBudget, BUDGETS[ladder.level]); await fire(); }
            if (v === "stuck") {
              c.stats.cuOuts = [...ladder.cuOuts];
              return this.abort(c, "stuck", { beat, tick: s.world?.tick, part: s.world?.partPending });
            }
          }
        }
      }
      await sleep(2);
    }
    c.stats.cuOuts = [...ladder.cuOuts];
    this.onGate(c, s, beat);
  }

  private onGate(c: MatchCtx, s: Snap, beat: number) {
    if (c.gateEmitted < beat) {
      c.gateEmitted = beat;
      this.d.events.push(c.mb, { kind: "GateReached", m: this.wm(c), beat, tick: s.arena!.gateTick, deadline_slot: s.arena!.deadlineSlot });
    }
    if ((s.world?.phase ?? 0) >= DIRECTOR.DONE || (this.cfg.version === "1.2" && s.arena!.over === 1)) this.startSettle(c);
  }

  // ================================================================== the end: settle / abort
  startSettle(c: MatchCtx) {
    if (c.settle) return;
    c.settle = this.finish(c).catch((e) => this.d.log("finish_error", { m: c.mb, err: String(e?.message ?? e).slice(0, 200) })).finally(() => { c.settle = null; });
  }

  /** Retries `f` with backoff until it succeeds or the bridge stops (review M1 / M2: an end step never gives up into a
   * state nobody resumes). */
  private async persist<T>(c: MatchCtx, what: string, f: () => Promise<T>): Promise<T | undefined> {
    for (let i = 0; !this.stopped; i++) {
      try { return await f(); }
      catch (e) {
        this.d.log(`${what}_retry`, { m: c.mb, attempt: i + 1, err: String((e as Error)?.message ?? e).slice(0, 200) });
        await sleep(Math.min(10_000, 250 * 2 ** Math.min(i, 6)));
      }
    }
    return undefined;
  }

  /** The end of a match, settled or aborted: end_sim (DONE), the markets (Track F; a Match with markets is not
   * finalized before they settle: program-gated.md v1.2 §5 / §14 Q4), finalize_match (commit + undelegate), and the
   * final state only once the Match is back on Solana. */
  private async finish(c: MatchCtx) {
    const auth = this.d.authority.publicKey;
    if (c.state !== "aborting" && c.state !== "finishing" && !c.abortReason) { c.state = "settling"; this.d.wal.match(c.mb, { state: "settling" }); }
    const base = async () => (await withRetry(() => this.d.base.getMultipleAccounts([c.mb]))).value[0];
    const done = await this.persist(c, "finish", async () => {
      let s = await c.poller.fresh();
      const mine = !!s.arena && b58(s.arena.matchAccount) === c.mb;
      if (!c.abortReason && mine && s.arena!.status === ARENA_STATUS.RUNNING && (s.world?.phase ?? 0) >= DIRECTOR.DONE) await this.decide(c, "end_sim", [this.pix.endSim(auth, c.keys)]);
      let bm = await base();
      let fin = c.stats.commits["finalize_match_action"] ?? c.stats.commits["finalize_match"] ?? "";
      if (bm && bm.owner === DELEGATION_PROGRAM.toBase58()) {
        s = (await c.poller.until((x) => !!x.match && (x.match.status === "completed" || x.match.status === "aborted"), 30_000)) ?? (() => { throw new Error("the Match is not final yet"); })();
        // markets (MATCH_ECON), or a W3c Completed gated match (finalize needs the receipt even without markets)
        if ((s.match!.flags & 0x80 || (this.cfg.w3c && s.match!.status === "completed")) && !(await this.settleMarkets(c))) return "markets_pending" as const;
        if (this.cfg.w3c) await this.treasuryCheck(c);
        // W3c: finalize_match_action (its Magic Action mints the vault Crown, item 13, as run-gated.ts f746af6 does);
        // review M3: after `actionAttempts` failed attempts (escrow empty, the action failing → the undelegation
        // reverted) plain finalize_match, and the Crown comes from the mint_rewards(13) retry
        const plain = !this.cfg.w3c || c.actionFails >= this.cfg.actionAttempts;
        // a finalize that landed before a restart is not sent again: wait for the undelegation it started
        const prior = await this.landedLife(c, ["finalize_match_action", "finalize_match"]);
        // R5 B5: an undelegation that is under way (a landed finalize, or the rollup answering 3007
        // AccountOwnedByWrongProgram: the Match is already being undelegated) is waited for, never re-sent
        // 3007 counts only from the finalize instruction itself (its index in the transaction), and only once the base
        // layer confirms the Match is still delegated (owner = the delegation program: the undelegation is pending)
        const is3007 = async (e: unknown, ix: number) => finalizeAnswered3007(e, ix) && (await base())?.owner === DELEGATION_PROGRAM.toBase58();
        if (prior) { fin = prior; c.undelegating = true; }
        else if (c.undelegating) { /* a finalize answered 3007 earlier: keep waiting */ }
        else if (!plain) {
          try { fin = await this.decide(c, "finalize_match_action", [cuLimit(400_000), this.pix.finalizeMatchAction(auth, c.m)]); c.undelegating = true; }
          catch (e) {
            if (!(await is3007(e, 1))) {
              c.actionFails++;
              if (c.actionFails >= this.cfg.actionAttempts) this.alert("finalize_action_fallback", { m: c.mb, attempts: c.actionFails, err: String((e as Error).message).slice(0, 160) });
              throw e;
            }
            c.undelegating = true;
          }
        } else {
          try { fin = await this.decide(c, "finalize_match", [this.pix.finalizeMatch(auth, c.m)]); c.undelegating = true; }
          catch (e) { if (await is3007(e, 0)) c.undelegating = true; else throw e; }
        }
        // the alert clock survives a restart (WAL), so a bridge restarted mid-undelegation alerts on time, once
        if (!c.undelegatingSince) { c.undelegatingSince = Date.now(); this.d.wal.match(c.mb, { undelegatingSince: c.undelegatingSince }); }
        for (let i = 0; i < 240 && (bm = await base())?.owner !== this.cfg.program.toBase58(); i++) await sleep(this.cfg.ownerPollMs);
        if (bm?.owner !== this.cfg.program.toBase58()) {
          if (Date.now() - c.undelegatingSince > this.cfg.undelegationAlertMs && !c.undelegationAlerted) {
            c.undelegationAlerted = true;
            this.d.wal.match(c.mb, { undelegationAlerted: true });
            this.alert("undelegation_stuck", { m: c.mb, since: new Date(c.undelegatingSince).toISOString(), why: "finalize landed (or 3007) but the Match is not back on Solana: MagicBlock's commit retry / support" });
          }
          throw new Error("the undelegation is under way but the Match is not back on Solana yet");
        }
      }
      if (!bm) throw new Error("the Match is not on Solana");
      fin = fin || this.walSig(c, "finalize_match_action") || this.walSig(c, "finalize_match");
      return { mv: decodeMatch(bm.data), fin, raw: bm.data };
    });
    if (!done) return;
    if (done === "markets_pending") {
      c.state = "markets_pending";
      this.d.wal.match(c.mb, { state: "markets_pending" });
      this.d.log("markets_pending", { m: c.mb, why: "MATCH_ECON: markets settle before finalize (Track F)" });
      return;
    }
    const { mv, fin } = done;
    c.state = mv.status === "aborted" ? "aborted" : "settled";
    // review H2: the vault Crown is a WAL'd background step of its own (crownPending until crownDone): a failing mint
    // never holds the Settled event or the arena
    const crownPending = this.cfg.w3c && this.owesCrown(done.raw);
    // review M6: the econ commits are a WAL'd step of their own (econPending until econDone), resumed after a restart
    this.d.wal.match(c.mb, { state: c.state, champion: mv.champion, econPending: this.cfg.markets && this.cfg.econCommit, crownPending });
    if (c.state === "settled") this.d.events.push(c.mb, { kind: "Settled", m: this.wm(c), champion: mv.champion, tx: fin, status: mv.status });
    this.d.log("match_final", { m: c.mb, state: c.state, champion: mv.champion, stats: this.summary(c) });
    if (c.ttl) { clearTimeout(c.ttl); c.ttl = null; }
    await c.poller.stop();
    this.crowd.startEcon(c); // the arena's next open_markets waits for it (crowd.open)
    this.release(c);
    if (crownPending) this.startCrown(c);
  }

  /** The last WAL signature of a lifecycle step (`life:<m>:<what>`): the tx of a step that landed before a restart. */
  private walSig(c: MatchCtx, what: string): string {
    const j = this.d.wal.jobs.get(`life:${c.mb}:${what}`);
    return j?.sigs.length ? j.sigs[j.sigs.length - 1].sig : "";
  }
  /** The first WAL signature of these lifecycle steps that landed without error ("" = none). */
  private async landedLife(c: MatchCtx, whats: string[]): Promise<string> {
    const sigs = whats.flatMap((w) => (this.d.wal.jobs.get(`life:${c.mb}:${w}`)?.sigs ?? []).map((x) => x.sig));
    if (!sigs.length) return "";
    const st = await withRetry(() => this.d.er.getSignatureStatuses(sigs));
    const i = st.findIndex((x) => x && !x.err);
    return i >= 0 ? sigs[i] : "";
  }
  /** A WAL record written against another chain (genesis), or marked abandoned: never resumed, never holds an arena. */
  otherChain(rec: Record<string, unknown>): boolean { return !!rec.abandoned || (!!rec.genesis && !!this.d.genesis && rec.genesis !== this.d.genesis); }
  /** Alerts: a log line `ALERT_<what>` and a record (tests, metrics). */
  readonly alerts: { what: string; m?: string; at: number }[] = [];
  alert(what: string, o: Record<string, unknown>) {
    this.alerts.push({ what, m: o.m as string | undefined, at: Date.now() });
    this.d.log(`ALERT_${what}`, o);
  }
  /** VAULT set and the Crown not minted yet (receipt extension xflags, receipt flags). */
  private owesCrown(d: Buffer): boolean {
    return d.length >= MATCH.EXT + 36 && (d[MATCH.EXT + 2] & XFLAG.VAULT) !== 0 && (d[MATCH.RECEIPT] & RFLAG.CROWN_MINTED) === 0;
  }
  /** Before finalize (W3c): the treasury pays the Crown asset's rent; below `treasuryMin` the Magic Action skips the
   * item (still_owed) and the retry fails, so say so before it happens (review H2). */
  private async treasuryCheck(c: MatchCtx) {
    try {
      const t = (await withRetry(() => this.d.base.getMultipleAccounts([this.pdas.treasury().toBase58()]))).value[0];
      const lamports = t?.lamports ?? 0;
      if (lamports < this.cfg.treasuryMin) this.alert("treasury_low", { m: c.mb, lamports, min: this.cfg.treasuryMin });
    } catch { /* a read failure is not a reason to hold the settle */ }
  }

  /** W3c (program-gated.md §12, review H2 / M4): the vault Crown as a background step after the Match is final on
   * Solana. Waits `crownWaitMs` and re-reads first (the finalize's Magic Action may still be minting it); then, while
   * VAULT is set and the Crown is not minted, `mint_rewards` what = 13, owner = the ArenaVault PDA `["vault", arena]`
   * (never what = 0 to the claim key), with backoff and an alert from the 3rd failure; idempotent (NothingToMint 6039).
   * WAL: crownPending until crownDone; resumed after a restart. */
  startCrown(c: MatchCtx) {
    if (c.crown || this.stopped) return;
    c.crown = this.crownLoop(c).catch((e) => this.d.log("crown_error", { m: c.mb, err: String(e?.message ?? e).slice(0, 200) })).finally(() => { c.crown = null; });
  }
  private async crownLoop(c: MatchCtx) {
    const read = async () => (await withRetry(() => this.d.base.getMultipleAccounts([c.mb]))).value[0];
    await sleep(this.cfg.crownWaitMs);
    for (let i = 0; !this.stopped; i++) {
      try {
        const bm = await read();
        if (!bm) throw new Error("the Match is not on Solana");
        if (!this.owesCrown(bm.data)) break;
        const vault = this.pdas.vault(new PublicKey(bm.data.subarray(MATCH.EXT + 4, MATCH.EXT + 36)));
        await this.decide(c, "mint_rewards:13", [cuLimit(300_000), this.crowd.ix.mintRewards(this.d.authority.publicKey, c.m, 13, vault)], [this.d.authority], this.d.baseLane).catch((e) => this.tolerate(e, ["6039"]));
        const again = await read();
        if (!again || this.owesCrown(again.data)) throw new Error("the vault Crown is not minted yet");
        this.d.events.push(c.mb, { kind: "CrownToVault", m: this.wm(c), asset: this.pdas.crown(c.m).toBase58(), vault: vault.toBase58(), tx: this.walSig(c, "mint_rewards:13") });
        break;
      } catch (e) {
        if (i >= 2) this.alert("vault_crown_retry", { m: c.mb, attempt: i + 1, err: String((e as Error)?.message ?? e).slice(0, 200) });
        await sleep(Math.min(this.cfg.crownBackoffMaxMs, 250 * 2 ** Math.min(i, 6)));
      }
    }
    if (!this.stopped) this.d.wal.match(c.mb, { crownDone: true });
  }

  /** Track F (markets.md §8 / §9.2): settle + pay every market of the match from chain results (Aborted = full
   * refund), then the receipt. False = blocked (P6 sealed commits pending) → `markets_pending`. */
  private async settleMarkets(c: MatchCtx): Promise<boolean> { return this.crowd.settle(c); }

  /** The `abort` job (bridge-api v1.2 §2): idempotent per match; answers once the abort transaction landed (or the
   * chain already shows the match aborted / over), then the rest of the procedure runs in the background. */
  async abortJob(mb: string, body: any): Promise<{ tx: string }> {
    const c = this.ctxOf(mb);
    const reason = typeof body?.reason === "string" ? body.reason.slice(0, 64) : "gateway";
    if (c.abortTx !== null) return { tx: c.abortTx };
    if (c.state === "settled" || c.state === "settling" || c.state === "markets_pending") throw named("MatchOver");
    if (!c.abortReason) void this.abort(c, reason, { beat: c.poller.snap?.arena?.beat });
    for (const t0 = Date.now(); c.abortTx === null; ) {
      if (Date.now() - t0 > 20_000) throw transport("abort in progress: retry with the same key");
      await sleep(25);
    }
    // answer once a poll shows it (a `/world` right after the answer must not read a snapshot from before the abort)
    await c.poller.until((x) => x.match?.status === "aborted" || x.arena?.status !== ARENA_STATUS.RUNNING || b58(x.arena!.matchAccount) !== c.mb, 5_000).catch(() => null);
    return { tx: c.abortTx };
  }

  /** bridge-api v1.2 §5: `Aborted` once the chain shows the match aborted by anyone (Match Aborted, `over == 2`, the
   * arena ABORTED while it holds this match): the event (tx empty) and the rest of the procedure (finalize). */
  observeAbort(c: MatchCtx, s: Snap) {
    if (c.abortReason || FINAL.includes(c.state) || c.state === "creating") return;
    const mine = !!s.arena && b58(s.arena.matchAccount) === c.mb;
    if (s.match?.status === "aborted" || (mine && (s.arena!.over === 2 || s.arena!.status === ARENA_STATUS.ABORTED))) void this.abort(c, "observed", { beat: s.arena?.beat });
  }

  /** The abort procedure (program-gated.md v1.2 §5, review H2): abort_match **and** abort_arena in one transaction
   * (no decision instruction can land in between), retried until it lands; the `Aborted` event; then `finish`. Used by
   * the stuck verdict, the VRF timeout and the lobby TTL. */
  async abort(c: MatchCtx, reason: string, at: Record<string, unknown>) {
    if (c.abortReason) return;
    c.abortReason = reason;
    c.state = "aborting";
    this.d.wal.match(c.mb, { state: "aborting", reason });
    this.d.log("ALERT_abort", { m: c.mb, reason, ...at });
    const auth = this.d.authority.publicKey;
    const tx = await this.persist(c, "abort", async () => {
      const s = await c.poller.fresh();
      const ixs = [];
      const mine = !!s.arena && b58(s.arena.matchAccount) === c.mb;
      const live = mine && s.arena!.status === ARENA_STATUS.RUNNING;
      if (s.match && !["aborted", "completed"].includes(s.match.status)) ixs.push(this.pix.abortMatch(auth, c.m, 7));
      // one transaction: abort_match, a crank (it sees the Match Aborted while the arena still RUNS: v1.2 P6 sets
      // `over = 2`, the program does that only for a RUNNING arena), abort_arena
      // the final program's abort_arena sets `over = 2` on a GATED arena itself: no crank in the abort transaction
      // (a v1.1 program has no `over`; then a crank after the abort_match stops ticking just as well)
      if (live && ixs.length && this.cfg.version === "1.1") ixs.push(this.pix.crank(c.keys, c.m, BUDGETS[3]));
      if (mine && s.arena!.status !== ARENA_STATUS.ABORTED && s.arena!.status !== ARENA_STATUS.IDLE) ixs.push(this.pix.abortArena(auth, c.keys));
      return ixs.length ? this.decide(c, "abort", [cuLimit(CRANK_CU), ...ixs]) : "";
    });
    if (tx === undefined) return;
    c.abortTx = tx;
    if (!c.abortedEmitted) {
      c.abortedEmitted = true;
      this.d.wal.match(c.mb, { abortedEmitted: true });
      this.d.events.push(c.mb, { kind: "Aborted", m: this.wm(c), reason, tx, ...at });
    }
    c.state = "finishing";
    this.d.wal.match(c.mb, { state: "finishing" });
    // tracked like startSettle's, so stop() waits for it (no job-log write after the log is closed)
    const fin = this.finish(c).finally(() => { if (c.settle === fin) c.settle = null; });
    c.settle = fin;
    await fin;
  }

  summary(c: MatchCtx) {
    const st = c.stats;
    return { batches: st.batch.batches, txs: st.batch.txs, singles: st.batch.singles, settledLocally: st.batch.settledLocally, maxBatch: Math.max(0, ...st.batch.sizes), cranks: st.cranks, ladderDrops: st.ladderDrops, lowestBudget: st.lowestBudget, cuOuts: st.cuOuts, lifecycleTx: Object.keys(st.commits) };
  }

  // ================================================================== reads
  wireWorld(c: MatchCtx, s: Snap) {
    const a = s.arena, w = s.world;
    if (!a || !w || b58(a.matchAccount) !== c.mb) throw unknownMatch();
    const dropsOk = s.drops && s.drops.length >= 72 && b58(s.drops.subarray(40, 72)) === c.mb;
    return {
      core_version: w.coreVersion, beat: a.beat, gate_reached: a.gateReached, gate_tick: a.gateTick, world_b64: Buffer.from(w.bytes).toString("base64"),
      cur_intents: Buffer.from(a.curIntents).toString("hex"), live_mask: a.live, auto_mask: a.auto, elig_mask: a.elig, drop_cut: a.dropCut, drop_next: a.dropNext,
      drops: Buffer.from(dropsOk ? dropKinds(s.drops) : []).toString("hex"), world_account: c.keys.world.toBase58(),
      // v1.2 extras (a v1.1 reader ignores them)
      deadline_slot: a.deadlineSlot, slot: s.slot, slot_ms: a.slotMs, over: a.over, tick: w.tick, part: w.partPending, phase: w.phase, commit_mask: a.commitMask, reveal_mask: a.revealMask,
    };
  }
  async world(mb: string) {
    const c = this.running(mb);
    const s = c.poller.snap && Date.now() - c.poller.snap.at < this.cfg.pollMs ? c.poller.snap : await c.poller.fresh();
    return this.wireWorld(c, s);
  }
  async deadline(mb: string, beat: number, waitMs: number) {
    const c = this.running(mb);
    const s = await c.poller.until((x) => !!x.arena && (x.arena.beat !== beat || x.slot >= x.arena.deadlineSlot), Math.min(30_000, waitMs));
    return { ready: !!s };
  }
  async gate(mb: string, beat: number, waitMs: number) {
    const c = this.running(mb);
    const s = await c.poller.until((x) => this.gateOf(x, beat) && x.arena!.beat === beat + 1, Math.min(30_000, waitMs));
    return s ? { ready: true, world: this.wireWorld(c, s) } : { ready: false };
  }

  // ================================================================== resume from chain (daemon.ts driveMatch)
  /** Rebuilds every unfinished match of the job log from the chain and continues it: create steps, crank to the gate,
   * settle, or the abort procedure. Returns what it did per match. */
  async resume(): Promise<Record<string, string>> {
    const out: Record<string, string> = {};
    for (const rec of this.d.wal.matches.values()) {
      // a record of another chain (the local stack was reset under a kept data dir): nothing of it exists here
      if (this.otherChain(rec)) {
        if (!rec.abandoned) { this.d.wal.match(String(rec.m), { abandoned: "other_chain" }); this.alert("wal_other_chain", { m: rec.m, genesis: rec.genesis, current: this.d.genesis, why: "a WAL record of another chain: not resumed, holds nothing" }); }
        out[String(rec.m)] = "other_chain";
        continue;
      }
      if (FINAL.includes(rec.state as State)) {
        // review M6: a finished match whose econ commits had not completed: run them again (WAL-checked, idempotent)
        if (rec.crownPending && !rec.crownDone) {
          try {
            const keys = await this.arenaKeysOf(Number(rec.arenaId));
            const c = this.newCtx(String(rec.key), Buffer.from(String(rec.matchId), "hex"), keys, { agentMask: Number(rec.agentMask), windowMs: Number(rec.windowMs), finalAlive: null }, rec.state as State);
            this.matches.delete(c.mb); this.release(c);
            this.startCrown(c);
            out[c.mb] = "crown";
          } catch (e) { out[String(rec.m)] = `error:${(e as Error).message}`; }
        }
        if (rec.econPending && !rec.econDone) {
          try {
            const keys = await this.arenaKeysOf(Number(rec.arenaId));
            const c = this.newCtx(String(rec.key), Buffer.from(String(rec.matchId), "hex"), keys, { agentMask: Number(rec.agentMask), windowMs: Number(rec.windowMs), finalAlive: null }, rec.state as State);
            this.matches.delete(c.mb); this.release(c);
            this.crowd.startEcon(c);
            out[c.mb] = "econ";
          } catch (e) { out[String(rec.m)] = `error:${(e as Error).message}`; }
        }
        continue;
      }
      const matchId = Buffer.from(String(rec.matchId), "hex");
      let keys: ArenaKeys;
      try { keys = await this.arenaKeysOf(Number(rec.arenaId)); } catch (e) { out[String(rec.m)] = `error:${(e as Error).message}`; continue; }
      const c = this.newCtx(String(rec.key), matchId, keys, { agentMask: Number(rec.agentMask), windowMs: Number(rec.windowMs), finalAlive: rec.finalAlive == null ? null : Number(rec.finalAlive) }, rec.state as State);
      if (rec.seed) c.seed = Buffer.from(String(rec.seed), "hex");
      for (const x of (rec.seats as { slot: number; claimKey: string | null; callsign: string | null }[] | undefined) ?? []) c.seats.set(x.slot, { claimKey: x.claimKey ? unb58(x.claimKey) : null, callsign: x.callsign ? Buffer.from(x.callsign) : null });
      c.abortedEmitted = !!rec.abortedEmitted;
      c.dropsSeen = Number(rec.dropsSeen ?? 0); c.marketsSettledEmitted = !!rec.marketsSettledEmitted;
      c.undelegatingSince = Number(rec.undelegatingSince ?? 0); c.undelegationAlerted = !!rec.undelegationAlerted;
      const s = await c.poller.fresh();
      const a = s.arena;
      const mine = !!a && b58(a.matchAccount) === c.mb;
      if (rec.state === "creating") {
        // continue the create now (its retry, same key → same match, joins this run through `inflight`)
        out[c.mb] = "create";
        const k = String(rec.key);
        void this.inflight.run(k, () => this.runCreate(c).then(() => this.createResponse(c))).then((res) => this.d.wal.done(k, res)).catch((e) => { this.d.log("resume_create_failed", { m: c.mb, err: String(e?.message ?? e).slice(0, 200) }); this.armCreateTtl(c); });
        continue;
      }
      if (s.match?.status === "aborted" || rec.state === "aborting" || rec.state === "finishing") { out[c.mb] = "abort"; c.state = "running"; void this.abort(c, String(rec.reason ?? "resumed"), { beat: a?.beat }); continue; }
      if (rec.state === "markets_pending") { out[c.mb] = "finish"; this.startSettle(c); continue; }
      if (!mine) { out[c.mb] = "settle"; this.startSettle(c); continue; }
      if (a!.status === ARENA_STATUS.DONE || (s.world?.phase ?? 0) >= DIRECTOR.DONE || rec.state === "settling") { out[c.mb] = "settle"; this.startSettle(c); continue; }
      c.state = "running";
      c.gateEmitted = a!.gateReached ? a!.beat - 1 : a!.beat - 2;
      if (!a!.gateReached || s.world?.partPending) { out[c.mb] = `crank:${a!.beat - 1}`; this.startCrank(c, a!.beat - 1); }
      else out[c.mb] = `gate:${a!.beat}`;
      this.d.log("resumed", { m: c.mb, beat: a!.beat, gate: a!.gateReached, action: out[c.mb] });
    }
    return out;
  }

  async stop() {
    this.stopped = true;
    for (const c of this.matches.values()) { await c.poller.stop(true); }
    await Promise.allSettled([...this.matches.values()].flatMap((c) => [c.crank, c.settle, c.crown].filter(Boolean) as Promise<void>[]));
    await Promise.allSettled([...this.crowd.pending.values()].map((x) => x.p));
  }
}

type SeatRec = { slot: number; claimKey: string | null; callsign: string | null };
/** The WAL form of a create's seats (slot order). */
function seatList(m: Map<number, { claimKey: Buffer | null; callsign: Buffer | null }>): SeatRec[] {
  return [...m].sort(([a], [b]) => a - b).map(([slot, v]) => ({ slot, claimKey: v.claimKey ? b58(v.claimKey) : null, callsign: v.callsign ? v.callsign.toString() : null }));
}
function sameSeats(a: SeatRec[], b: SeatRec[]): boolean {
  const k = (x: SeatRec[]) => JSON.stringify([...x].sort((p, q) => p.slot - q.slot).map((y) => [y.slot, y.claimKey ?? null, y.callsign ?? null]));
  return k(a) === k(b);
}

/** R5 B5: the transaction failed with Custom 3007 (AccountOwnedByWrongProgram: the Match is already undelegating) at
 * the finalize instruction's own index `ix`, not at another instruction of the transaction. */
export function finalizeAnswered3007(e: unknown, ix: number): boolean {
  const ie = (e as any)?.outcome?.err?.InstructionError;
  return Array.isArray(ie) && ie[0] === ix && ie[1]?.Custom === 3007;
}
