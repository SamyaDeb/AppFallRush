// A chain emulator for the bridge's tests and the contract suite: the gated `fall_rush_arena` program's rules
// (program-gated.md v1.1 §4, v1.2 seams behind `version`) over the real account byte layouts, behind a JSON-RPC
// surface (getMultipleAccounts, getSlot, getLatestBlockhash, getGenesisHash, sendTransaction with preflight,
// getSignatureStatuses, getTransaction). It decodes the bridge's real transactions (web3.js wire format, signatures
// verified), so batching, error-index mapping, polling, the ladder and resume run exactly as against a validator.
// The World does not simulate: gates replay a real match's Worlds (fixture.ts); a crank advances `ticksPerCrank` ticks.
// Fault injection: 429s, timeouts, dropped sends, blockhash expiry (slot jumps), ticks that need more compute than a
// budget fits (CU-out ladder / stuck), a slow VRF.
// NOT the program: no rush-core, no fees, no rent; `live` (who must reveal) = elig from beat `rushFrom` on.
import { PublicKey, Transaction } from "@solana/web3.js";
import bs58 from "bs58";
import { createHash } from "node:crypto";
import { ARENA, ARENA_STATUS, DIRECTOR, INPUT, MATCH, N, WORLD, XFLAG } from "../layout.ts";
import { ARENA_PROGRAM_ID, COMPUTE_BUDGET, DELEGATION_PROGRAM, IX_BY_DISC, Pdas, commitment, disc, type IxName, type ProgramVersion } from "../ix.ts";
import { EPHEMERAL_SPL_TOKEN } from "../markets.ts";
import { EconEmu, SLOT, SLOTS_OFF } from "./econ.ts";
import { RpcError, type RpcTransport } from "../rpc.ts";
import { gateTick, loadFixture, type Fixture } from "./fixture.ts";

const sha = (...p: (Buffer | Uint8Array | string)[]) => { const h = createHash("sha256"); for (const x of p) h.update(x); return h.digest(); };
const AUTO = [0, 0xff];
const ECON_DISC = disc("econ"), P6_DISC = disc("p6");
/** instructions only sent to the rollup (econ: every op but 11 mint_rewards, which runs on Solana) */
const ER_ONLY = new Set(["request_deal", "finalize_match", "finalize_match_action", "econ"]);
/** instruction name for the logs: the gated set, or `econ:<op>` / `p6:<op>` */
function ixName(d: Uint8Array): string | undefined {
  const h = Buffer.from(d.subarray(0, 8));
  if (h.equals(ECON_DISC)) return `econ:${d[8]}`;
  if (h.equals(P6_DISC)) return `p6:${d[8]}`;
  return IX_BY_DISC.get(h.toString("hex"));
}

export interface EmuFaults {
  /** the next N RPC requests fail with HTTP 429 */
  rate429: number;
  /** the next N RPC requests time out (transient) */
  timeouts: number;
  /** sendTransaction accepts but the next N transactions never land */
  dropSends: number;
  /** tick → the largest crank budget that fits in 1.4M CU (0 = none: the tick can never finish) */
  heavy: Map<number, number>;
  /** cranks that land fine but make no progress (a validator that stalls) */
  stall: boolean;
  /** finalize_match_action's Magic Action does not mint the vault Crown (the mint_rewards retry must) */
  actionMintFails: boolean;
  /** the Magic Action's mint lands this long after the Match is back on Solana (a slow action) */
  actionMintDelayMs: number;
  /** the rollup's commit of a finalized Match fails: it stays undelegating, never reaches Solana */
  undelegationFails: boolean;
  /** the next N landed transactions' statuses stay invisible for `statusLagMs` (an RPC node lagging behind) */
  lagNext: number;
  statusLagMs: number;
  /** instruction name → the next N such instructions fail with this program error code */
  failIx: Map<string, { n: number; code: number }>;
  /** RPC method → the next N calls of it fail (transient) */
  failMethods: Map<string, number>;
}

export interface EmuOpts {
  slotMs: number;
  vrfMs: number;
  ticksPerCrank: number;
  rushFrom: number;
  version: ProgramVersion;
  fixture: Fixture;
  /** the authority allowed to sign set-up instructions */
  authority: PublicKey;
  champion: number;
  /** ms between finalize_match and the Match being back on Solana */
  undelegateMs: number;
  /** the W3c build (cp/e-settle): join_agent(slot, wallet, callsign) + the Match account */
  w3c: boolean;
  /** setupArena also creates the arena's 5 Markets + DropQueue (init_econ + delegate, Track F) */
  econ: boolean;
}

interface Acc { owner: string; data: Buffer }
interface TxRec { slot: number; err: unknown; cu: number; logs: string[]; visibleAt: number }
interface MatchEmu { vrfAt: number; seed: Buffer; beat: number; undelegateAt: number; actionMint?: boolean; undelegating?: boolean }

export class Emulator {
  readonly o: EmuOpts;
  readonly pdas = new Pdas(ARENA_PROGRAM_ID);
  readonly accounts = new Map<string, Acc>();
  readonly txs = new Map<string, TxRec>();
  readonly faults: EmuFaults = { rate429: 0, timeouts: 0, dropSends: 0, heavy: new Map(), stall: false, actionMintFails: false, actionMintDelayMs: 0, undelegationFails: false, lagNext: 0, statusLagMs: 0, failIx: new Map(), failMethods: new Map() };
  readonly counts = new Map<string, number>();
  /** instruction name → landed ok count */
  readonly applied = new Map<string, number>();
  private t0 = Date.now();
  slotOffset = 0;
  private mx = new Map<string, MatchEmu>();
  /** arena key → crank progress state of the running beat */
  private prog = new Map<string, { beat: number; target: number; markTick: number }>();
  readonly genesis = sha("emulator-genesis").toString("hex");
  /** lamports of accounts whose balance matters (the DropQueue's commit runway, the top-up payer); others read 1 */
  readonly lamports = new Map<string, number>();
  /** Track F: econ ops, drop ingestion, fee-vault commits (emulator/econ.ts) */
  readonly econ: EconEmu;

  constructor(o: Partial<EmuOpts> & { authority: PublicKey }) {
    this.o = { slotMs: 50, vrfMs: 300, ticksPerCrank: 8, rushFrom: 2, version: "1.2", fixture: o.fixture ?? loadFixture(), champion: 3, undelegateMs: 200, w3c: true, econ: true, ...o };
    this.lamports.set(this.pdas.treasury().toBase58(), 1_000_000_000); // the treasury pays Crown assets (≥ 10M lamports)
    this.econ = new EconEmu({ pdas: this.pdas, get: (k) => this.get(k), put: (k, d, owner) => this.put(k, d, owner), lamports: this.lamports });
    this.econ.beats = this.o.fixture.worlds.length - 1;
    this.econ.champion = this.o.champion;
  }

  // ------------------------------------------------------------------ clock
  slot() { return 1_000 + Math.floor((Date.now() - this.t0) / this.o.slotMs) + this.slotOffset; }
  blockhashOf(slot: number) { return bs58.encode(sha("bh", String(slot))); }
  private bhSlot = new Map<string, number>();
  /** signatures the network "lost": resending the same bytes never lands them */
  private lost = new Set<string>();
  /** instruction name → every execution, failed and simulated ones included (tests: nothing re-sent) */
  readonly ixAttempts = new Map<string, number>();
  /** byte-identical resends of a landed transaction (rejected as already processed) */
  dupes = 0;
  /** the instruction names of every landed transaction, in order (tests: what went into one transaction) */
  readonly landedIx: { sig: string; names: string[]; err: unknown }[] = [];

  // ------------------------------------------------------------------ set-up (what tools/keeper/setup.ts does on chain)
  setupArena(id: number): PublicKey {
    const arena = this.pdas.arena(id);
    const a = Buffer.alloc(ARENA.LEN);
    Buffer.from(this.o.authority.toBytes()).copy(a, ARENA.AUTHORITY);
    const maps = Array.from({ length: 5 }, (_, i) => sha("map", String(id), String(i)));
    maps.forEach((m, i) => m.copy(a, ARENA.MAPS + 32 * i));
    for (let s = 0; s < N; s++) this.pdas.input(arena, s).toBuffer().copy(a, ARENA.INPUTS + 32 * s);
    a[ARENA.ID] = id; a[ARENA.STATUS] = ARENA_STATUS.IDLE; a[ARENA.SLOT_MS] = this.o.slotMs;
    this.put(arena, a);
    const w = Buffer.alloc(WORLD.LEN_TOTAL);
    arena.toBuffer().copy(w, WORLD.ARENA);
    w.writeUInt16LE(3, WORLD.CORE_VERSION);
    this.put(this.pdas.world(arena), w);
    this.put(this.pdas.evlog(arena), Buffer.alloc(64));
    for (let s = 0; s < N; s++) this.put(this.pdas.input(arena, s), Buffer.alloc(INPUT.LEN));
    if (!this.accounts.has(this.pdas.config().toBase58())) this.put(this.pdas.config(), Buffer.alloc(64));
    if (this.o.econ) this.econ.setupArena(id, arena);
    return arena;
  }
  private put(k: PublicKey, data: Buffer, owner = ARENA_PROGRAM_ID.toBase58()) { this.accounts.set(k.toBase58(), { owner, data }); }
  get(k: PublicKey | string) { return this.accounts.get(typeof k === "string" ? k : k.toBase58()); }

  // ------------------------------------------------------------------ JSON-RPC
  transport(): RpcTransport {
    return async (method, params) => {
      this.counts.set(method, (this.counts.get(method) ?? 0) + 1);
      await Promise.resolve();
      if (this.faults.rate429 > 0) { this.faults.rate429--; throw new RpcError(`${method}: HTTP 429`, true, 429); }
      if (this.faults.timeouts > 0) { this.faults.timeouts--; throw new RpcError(`${method}: timeout`, true); }
      const fm = this.faults.failMethods.get(method);
      if (fm) { this.faults.failMethods.set(method, fm - 1); throw new RpcError(`${method}: HTTP 503`, true, 503); }
      this.tickTimers();
      return this.handle(method, params);
    };
  }

  /** A JSON-RPC request body → response body (for serving the emulator over HTTP). */
  async http(body: any): Promise<any> {
    try { return { jsonrpc: "2.0", id: body.id, result: await this.transport()(body.method, body.params ?? []) }; }
    catch (e) { const r = e as RpcError; return { jsonrpc: "2.0", id: body.id, error: { code: r.code ?? -32000, message: r.message, data: r.data } }; }
  }

  private ctx(value: unknown) { return { context: { slot: this.slot() }, value }; }

  private handle(method: string, p: any[]): any {
    switch (method) {
      case "getSlot": return this.slot();
      case "getGenesisHash": return bs58.encode(Buffer.from(this.genesis, "hex"));
      case "getLatestBlockhash": { const s = this.slot(); const h = this.blockhashOf(s); this.bhSlot.set(h, s); return this.ctx({ blockhash: h, lastValidBlockHeight: s + 150 }); }
      case "getAccountInfo": return this.ctx(this.wireOf(p[0]));
      case "getMultipleAccounts": return this.ctx((p[0] as string[]).map((k) => this.wireOf(k)));
      case "getSignatureStatuses": return this.ctx((p[0] as string[]).map((s) => { const t = this.txs.get(s); return t && Date.now() >= t.visibleAt ? { slot: t.slot, confirmations: 0, err: t.err, confirmationStatus: "processed" } : null; }));
      case "getTransaction": { const t = this.txs.get(p[0]); return t ? { slot: t.slot, meta: { err: t.err, computeUnitsConsumed: t.cu, logMessages: t.logs } } : null; }
      case "sendTransaction": return this.send(Buffer.from(p[0], "base64"), !!p[1]?.skipPreflight);
      default: throw new RpcError(`method not found: ${method}`, false, -32601);
    }
  }
  private wireOf(k: string) {
    const a = this.get(k), l = this.lamports.get(k);
    if (a) return { data: [a.data.toString("base64"), "base64"], owner: a.owner, lamports: l ?? 1, executable: false };
    return l !== undefined ? { data: ["", "base64"], owner: "11111111111111111111111111111111", lamports: l, executable: false } : null;
  }

  private tickTimers() {
    const now = Date.now();
    for (const [mk, me] of this.mx) {
      const acc = this.get(mk);
      if (!acc) continue;
      if (me.vrfAt && now >= me.vrfAt && acc.data[MATCH.STATUS] === 1) { acc.data[MATCH.STATUS] = 2; me.seed.copy(acc.data, MATCH.VRF_SEED); me.vrfAt = 0; }
      if (me.undelegateAt && now >= me.undelegateAt) {
        acc.owner = ARENA_PROGRAM_ID.toBase58(); me.undelegateAt = 0;
        // finalize_match_action's Magic Action (after the commit): item 13 when the receipt owes a vault Crown
        // still_owed: the treasury must pay the asset (else the action skips the item)
        if (me.actionMint) {
          me.actionMint = false;
          const mint = () => { if (this.econ.treasuryOk()) this.econ.mintCrown(acc.data, this.pdas.crown(new PublicKey(mk)), "action"); };
          if (this.faults.actionMintDelayMs) setTimeout(mint, this.faults.actionMintDelayMs).unref?.(); else mint();
        }
      }
    }
  }

  // ------------------------------------------------------------------ transactions
  private send(raw: Buffer, skipPreflight: boolean): string {
    let tx: Transaction;
    try { tx = Transaction.from(raw); } catch { throw new RpcError("invalid transaction", false, -32602); }
    const sig = bs58.encode(tx.signature!);
    if (this.txs.has(sig)) this.dupes++;
    if (this.txs.has(sig)) throw new RpcError("Transaction simulation failed: This transaction has already been processed", false, -32002, { err: "AlreadyProcessed" });
    if (!tx.verifySignatures()) throw new RpcError("Transaction signature verification failure", false, -32003);
    const bh = this.bhSlot.get(tx.recentBlockhash!);
    if (bh === undefined || this.slot() - bh > 150) throw new RpcError("Transaction simulation failed: Blockhash not found", false, -32002, { err: "BlockhashNotFound" });
    if (raw.length > 1232) throw new RpcError(`transaction too large: ${raw.length} bytes`, false, -32602);
    const signers = new Set(tx.signatures.filter((s) => s.signature).map((s) => s.publicKey.toBase58()));
    // the rollup (MagicBlock ER) refuses a writable account that is neither delegated nor the fee payer: modelled for
    // the rollup-only instructions that take a writable signer (R5 dry run B1: request_deal, finalize_match, econ)
    const payer = tx.feePayer!.toBase58();
    for (const ix of tx.instructions) {
      const n = ixName(ix.data);
      if (!n || !ER_ONLY.has(n.startsWith("econ:") || n.startsWith("p6:") ? (n === "econ:11" ? "" : "econ") : n)) continue;
      for (const k of ix.keys) {
        const key = k.pubkey.toBase58();
        if (k.isWritable && k.isSigner && key !== payer && this.get(key)?.owner !== DELEGATION_PROGRAM.toBase58())
          throw new RpcError("Transaction simulation failed: InvalidWritableAccount", false, -32002, { err: "InvalidWritableAccount" });
      }
    }
    const snapshot = new Map([...this.accounts].map(([k, v]) => [k, { owner: v.owner, data: Buffer.from(v.data) }]));
    // Track F effects outside the accounts (lamports, commit nonces, drops in the World) are part of the snapshot too
    const side = { lamports: new Map(this.lamports), econ: this.econ.snap() };
    const restoreAll = () => { this.restore(snapshot); this.lamports.clear(); for (const [k, v] of side.lamports) this.lamports.set(k, v); this.econ.restore(side.econ); };
    const r = this.execute(tx, signers);
    if (r.err && !skipPreflight) {
      restoreAll();
      throw new RpcError("Transaction simulation failed: Error processing Instruction", false, -32002, { err: r.err, logs: r.logs });
    }
    if (this.lost.has(sig) || this.faults.dropSends > 0) { if (!this.lost.has(sig)) { this.faults.dropSends--; this.lost.add(sig); } restoreAll(); return sig; }
    if (r.err) restoreAll(); // a failed transaction lands (fee paid) but changes nothing
    let visibleAt = 0;
    if (this.faults.lagNext > 0) { this.faults.lagNext--; visibleAt = Date.now() + this.faults.statusLagMs; }
    this.txs.set(sig, { slot: this.slot(), err: r.err, cu: r.cu, logs: r.logs, visibleAt });
    this.landedIx.push({ sig, names: tx.instructions.map((x) => (x.programId.equals(EPHEMERAL_SPL_TOKEN) ? "topup" : ixName(x.data) ?? "other")), err: r.err });
    if (!r.err) for (const n of r.names) this.applied.set(n, (this.applied.get(n) ?? 0) + 1);
    return sig;
  }
  private restore(s: Map<string, Acc>) { this.accounts.clear(); for (const [k, v] of s) this.accounts.set(k, v); }

  private execute(tx: Transaction, signers: Set<string>): { err: unknown; cu: number; logs: string[]; names: string[] } {
    let limit = 200_000 * tx.instructions.length, cu = 0;
    const logs: string[] = [], names: string[] = [];
    for (let i = 0; i < tx.instructions.length; i++) {
      const ix = tx.instructions[i];
      if (ix.programId.equals(COMPUTE_BUDGET)) { if (ix.data[0] === 2) limit = ix.data.readUInt32LE(1); continue; }
      const keys0 = () => ix.keys.map((k) => ({ key: k.pubkey.toBase58(), w: k.isWritable, s: k.isSigner && signers.has(k.pubkey.toBase58()) }));
      // Track F: the Ephemeral SPL top-up, and the program's econ / p6 entry points (emulator/econ.ts)
      const injE = this.faults.failIx.get(ixName(ix.data) ?? (ix.programId.equals(EPHEMERAL_SPL_TOKEN) ? "topup" : ""));
      if (injE && injE.n > 0 && (ix.programId.equals(EPHEMERAL_SPL_TOKEN) || ECON_DISC.equals(ix.data.subarray(0, 8)) || P6_DISC.equals(ix.data.subarray(0, 8)))) { injE.n--; return { err: { InstructionError: [i, { Custom: injE.code }] }, cu, logs, names }; }
      const ex = ix.programId.equals(EPHEMERAL_SPL_TOKEN) ? this.econ.topup(keys0(), Buffer.from(ix.data))
        : ix.programId.equals(ARENA_PROGRAM_ID) && ECON_DISC.equals(ix.data.subarray(0, 8)) ? this.econ.econ(keys0(), ix.data[8], Buffer.from(ix.data).readBigUInt64LE(9), Buffer.from(ix.data).readBigUInt64LE(17), Date.now())
        : ix.programId.equals(ARENA_PROGRAM_ID) && P6_DISC.equals(ix.data.subarray(0, 8)) ? this.econ.p6(keys0(), ix.data[8], Buffer.from(ix.data).readBigUInt64LE(9)) : null;
      if (ex) {
        cu += ex.cu;
        if (ex.err !== undefined) return { err: { InstructionError: [i, typeof ex.err === "number" ? { Custom: ex.err } : ex.err] }, cu, logs, names };
        names.push(ixName(ix.data) ?? "topup");
        continue;
      }
      if (!ix.programId.equals(ARENA_PROGRAM_ID)) return { err: { InstructionError: [i, "IncorrectProgramId"] }, cu, logs, names };
      const name = IX_BY_DISC.get(Buffer.from(ix.data.subarray(0, 8)).toString("hex"));
      if (!name) return { err: { InstructionError: [i, "InvalidInstructionData"] }, cu, logs, names };
      const keys = ix.keys.map((k) => ({ key: k.pubkey.toBase58(), w: k.isWritable, s: k.isSigner && signers.has(k.pubkey.toBase58()) }));
      this.ixAttempts.set(name, (this.ixAttempts.get(name) ?? 0) + 1);
      const inj = this.faults.failIx.get(name);
      if (inj && inj.n > 0) { inj.n--; return { err: { InstructionError: [i, { Custom: inj.code }] }, cu, logs, names }; }
      const r = this.ix(name, keys, Buffer.from(ix.data.subarray(8)), limit - cu);
      cu += r.cu;
      logs.push(`Program ${ARENA_PROGRAM_ID.toBase58()} invoke [1]`, `Program log: Instruction: ${name}`);
      if (r.err !== undefined) {
        logs.push(`Program ${ARENA_PROGRAM_ID.toBase58()} failed`);
        return { err: { InstructionError: [i, typeof r.err === "number" ? { Custom: r.err } : r.err] }, cu, logs, names };
      }
      names.push(name);
      if (cu > limit) return { err: { InstructionError: [i, "ComputationalBudgetExceeded"] }, cu: limit, logs, names };
    }
    return { err: null, cu, logs, names };
  }

  // ------------------------------------------------------------------ the program
  private ix(name: IxName, k: { key: string; w: boolean; s: boolean }[], d: Buffer, cuLeft: number): { err?: number | string; cu: number } {
    const E = (code: number, cu = 5_000) => ({ err: code, cu });
    const ok = (cu: number) => ({ cu });
    const acc = (i: number) => (k[i] ? this.get(k[i].key) : undefined);
    const authOk = (arenaData: Buffer) => k[0]?.s && Buffer.from(arenaData.subarray(ARENA.AUTHORITY, ARENA.AUTHORITY + 32)).equals(new PublicKey(k[0].key).toBuffer());
    switch (name) {
      case "create_match": {
        const id = d.subarray(0, 16), m = this.pdas.match(id);
        if (!k[0].s) return E(6000);
        if (k[2].key !== m.toBase58() || this.get(m)) return { err: "AccountAlreadyInUse", cu: 10_000 };
        const data = Buffer.alloc(MATCH.LEN);
        Buffer.from(id).copy(data, MATCH.MATCH_ID);
        data[MATCH.PLAYER_COUNT] = d[48]; data[MATCH.CHAMPION] = 255;
        for (let i = 0; i < d[48] && i < 20; i++) data[SLOTS_OFF + 4 * i] = SLOT.ALIVE; // create_match: every slot ALIVE
        this.put(m, data);
        this.mx.set(m.toBase58(), { vrfAt: 0, seed: Buffer.alloc(32), beat: 0, undelegateAt: 0 });
        return ok(20_000);
      }
      case "delegate_match": {
        const a = acc(5); if (!a || !k[0].s) return E(6000);
        if (a.data[MATCH.STATUS] !== 0) return E(6002);
        if (k[9]?.key === undefined) return E(6025);
        a.owner = DELEGATION_PROGRAM.toBase58();
        return ok(30_000);
      }
      case "open_lobby": {
        const a = acc(1); if (!a) return E(6025);
        if (!authOk(a.data)) return E(6000);
        if (a.data[ARENA.STATUS] === ARENA_STATUS.RUNNING) return E(6025);
        if (k.length < 3 + N || k.slice(3, 3 + N).some((x) => !x.w)) return E(6025);
        new PublicKey(d.subarray(0, 32)).toBuffer().copy(a.data, ARENA.MATCH_ACCOUNT);
        a.data[ARENA.STATUS] = ARENA_STATUS.LOBBY;
        a.data.writeUInt16LE(0, ARENA.AGENT_MASK); a.data.writeUInt16LE(0, ARENA.HUMAN_MASK);
        a.data.fill(0, ARENA.OWNERS, ARENA.OWNERS + 32 * N);
        a.data.fill(0, ARENA.GATE_REACHED, ARENA.LEN); // gate tail (keeps gate_mode)
        for (let s = 0; s < N; s++) { const inp = acc(3 + s); if (inp) inp.data.fill(0, INPUT.RING); }
        const w = this.get(this.pdas.world(new PublicKey(k[1].key)))!;
        w.data.fill(0, WORLD.TICK, WORLD.CORE_VERSION); w.data.fill(0, WORLD.BYTES);
        return ok(40_000);
      }
      case "request_deal": {
        const m = acc(2); if (!m || !k[0].s) return E(6000);
        if (m.data[MATCH.STATUS] !== 0) return E(6002);
        m.data[MATCH.STATUS] = 1;
        const me = this.mx.get(k[2].key)!;
        me.vrfAt = Date.now() + this.o.vrfMs;
        me.seed = this.forcedSeed ?? this.o.fixture.seed;
        return ok(30_000);
      }
      case "set_gate": {
        const a = acc(1); if (!a) return E(6025);
        if (!authOk(a.data)) return E(6000);
        if (a.data[ARENA.STATUS] === ARENA_STATUS.RUNNING) return E(6113);
        const mode = d[0], ms = d.readUInt32LE(1) || 10_000;
        if (mode > 1) return E(6113);
        if (this.o.version === "1.2" && mode === 0 && a.data.readUInt16LE(ARENA.AGENT_MASK) !== 0) return E(6113);
        a.data[ARENA.GATE_MODE] = mode;
        a.data.writeUInt32LE(Math.ceil(ms / this.o.slotMs), ARENA.WINDOW_SLOTS);
        return ok(5_000);
      }
      case "join_agent": {
        const a = acc(1); if (!a) return E(6025);
        if (!authOk(a.data)) return E(6000);
        const slot = d[0];
        if (slot >= N) return E(6005);
        if (a.data[ARENA.STATUS] !== ARENA_STATUS.LOBBY || a.data[ARENA.GATE_MODE] !== 1) return E(6113);
        // argument sizes as the built IDL (stricter than Anchor, which ignores trailing bytes: the bridge must send
        // exactly the deployed signature)
        const v12 = this.o.w3c;
        if (d.length !== (v12 ? 1 + 32 + 32 : 1 + 32) || k.length !== (v12 ? 6 : 5)) return { err: "InvalidInstructionData", cu: 3_000 };
        if (v12) {
          // CP-02: a set wallet (claim key) needs a callsign: 1-32 bytes of [A-Za-z0-9_-], zero padded
          const wallet = d.subarray(1, 33), cs = d.subarray(33, 65);
          const len = cs.indexOf(0) < 0 ? 32 : cs.indexOf(0);
          const okChars = [...cs.subarray(0, len)].every((x) => /[A-Za-z0-9_-]/.test(String.fromCharCode(x)));
          const padded = cs.subarray(len).every((x) => x === 0);
          if (!okChars || !padded || (len === 0 && wallet.some((x) => x !== 0))) return E(6113);
          // as the program: a read-only Match fails Anchor's `mut` constraint (ConstraintMut 2000), another Match
          // BadArenaState, a Match past Dealt InvalidStatus
          if (!k[5].w) return E(2000);
          if (k[5].key !== new PublicKey(a.data.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32)).toBase58()) return E(6025);
          const mm = acc(5); if (!mm || mm.data[MATCH.STATUS] > 2) return E(6002); // Created / Dealing / Dealt
        }
        const taken = (a.data.readUInt16LE(ARENA.AGENT_MASK) | a.data.readUInt16LE(ARENA.HUMAN_MASK)) >> slot & 1;
        if (taken) return E(6102);
        const seat = new PublicKey(k[3].key).toBuffer();
        for (let s = 0; s < N; s++) if (Buffer.from(a.data.subarray(ARENA.OWNERS + 32 * s, ARENA.OWNERS + 32 * s + 32)).equals(seat)) return E(6024);
        seat.copy(a.data, ARENA.OWNERS + 32 * slot);
        a.data.writeUInt16LE(a.data.readUInt16LE(ARENA.AGENT_MASK) | (1 << slot), ARENA.AGENT_MASK);
        const inp = acc(2)!; seat.copy(inp.data, INPUT.OWNER);
        if (this.o.version !== "1.1") inp.data.fill(0, INPUT.RING); // v1.2 P5
        if (v12) {
          // W3c: wallets[slot] = the claim key; id16 = sha256("fallrush-arena-agent-v1" ‖ callsign)[..16] into the receipt extension
          Buffer.from(d.subarray(1, 33)).copy(a.data, ARENA.WALLETS + 32 * slot);
          const cs = d.subarray(33, 65), mm = acc(5)!;
          const id16 = cs.every((x) => x === 0) ? Buffer.alloc(16) : sha("fallrush-arena-agent-v1", Buffer.from(cs.subarray(0, cs.indexOf(0) < 0 ? 32 : cs.indexOf(0)))).subarray(0, 16);
          id16.copy(mm.data, MATCH.EXT + 36 + 16 * slot);
        }
        return ok(8_000);
      }
      case "start_sim":
      case "start_final": {
        const a = acc(1), m = acc(3); if (!a || !m) return E(6025);
        if (!authOk(a.data)) return E(6000);
        if (a.data[ARENA.STATUS] !== ARENA_STATUS.LOBBY || a.data[ARENA.GATE_MODE] !== 1) return E(6025);
        if (m.data[MATCH.STATUS] !== 2) return E(6002);
        if (this.o.w3c) {
          // review M2 (require_econ, before the agent check as the program): remaining drop_queue, market_0 … market_4:
          // this arena's PDAs, existing, program-owned, their `arena` field this arena; else BadDropQueue 6114
          const arenaKey = new PublicKey(k[1].key), id = a.data[ARENA.ID];
          const want = [this.pdas.drops(arenaKey), ...Array.from({ length: 5 }, (_, j) => this.pdas.market(id, j))].map((x) => x.toBase58());
          if (k.length < 5 + 6 || want.some((x, j) => k[5 + j].key !== x || !this.get(x) || this.get(x)!.owner !== ARENA_PROGRAM_ID.toBase58() || !this.get(x)!.data.subarray(8 + (j === 0 ? 0 : 32), 8 + (j === 0 ? 0 : 32) + 32).equals(arenaKey.toBuffer()))) return E(6114);
        }
        const agent = a.data.readUInt16LE(ARENA.AGENT_MASK);
        if (!agent) return E(6113);
        if (name === "start_final") {
          const sl = [...d.subarray(0, 3)];
          if (new Set(sl).size !== 3) return E(6011);
          if (sl.some((s) => s >= N)) return E(6006);
        }
        const w = acc(2)!, f = this.o.fixture;
        this.setWorld(w.data, f.worlds[0], f.startTicks[0], 1);
        a.data[ARENA.STATUS] = ARENA_STATUS.RUNNING;
        a.data[ARENA.GATE_REACHED] = 1;
        a.data.writeUInt32LE(0, ARENA.BEAT);
        a.data.writeUInt32LE(f.startTicks[0], ARENA.GATE_TICK);
        a.data.writeUInt16LE(agent, ARENA.ELIG);
        for (let s = 0; s < N; s++) { a.data[ARENA.CUR_INTENTS + 2 * s] = AUTO[0]; a.data[ARENA.CUR_INTENTS + 2 * s + 1] = AUTO[1]; }
        a.data.writeBigUInt64LE(BigInt(this.slot() + a.data.readUInt32LE(ARENA.WINDOW_SLOTS)), ARENA.DEADLINE_SLOT);
        m.data[MATCH.STATUS] = 3;
        a.data[ARENA.DROP_NEXT] = 0; a.data[ARENA.DROP_CUT] = 0; // open_first_beat (CP-07)
        if (this.o.w3c) m.data[MATCH.EXT + 2] |= XFLAG.GATED; // agent_mask / arena are written by on_receipt
        this.econ.onStart(k[1].key, a.data, w.data, m.data, name === "start_final" ? [...d.subarray(0, 3)] : null);
        return ok(300_000);
      }
      case "commit_intent": {
        const a = acc(1), inp = acc(2); if (!a || !inp) return E(6025);
        const slot = d[0], beat = d.readUInt32LE(1), c = d.subarray(5, 37);
        if (!k[0].s || !Buffer.from(inp.data.subarray(INPUT.OWNER, INPUT.OWNER + 32)).equals(new PublicKey(k[0].key).toBuffer())) return E(6000, 7_530);
        const g = this.gateErr(a.data); if (g) return E(g, 7_530);
        if (beat !== a.data.readUInt32LE(ARENA.BEAT)) return E(6101, 7_530);
        if (slot >= N || !((a.data.readUInt16LE(ARENA.ELIG) >> slot) & 1)) return E(6103, 7_530);
        if (this.slot() >= Number(a.data.readBigUInt64LE(ARENA.DEADLINE_SLOT))) return E(6105, 7_530);
        const o = INPUT.RING + INPUT.REC * (beat % 8);
        if (inp.data.readUInt32LE(o) === beat && inp.data[o + 38] >= 1) return E(6104, 7_530);
        inp.data.writeUInt32LE(beat, o); Buffer.from(c).copy(inp.data, o + 4); inp.data[o + 38] = 1;
        a.data.writeUInt16LE(a.data.readUInt16LE(ARENA.COMMIT_MASK) | (1 << slot), ARENA.COMMIT_MASK);
        return ok(7_530);
      }
      case "reveal_intent": {
        const a = acc(1), inp = acc(2); if (!a || !inp) return E(6025);
        if (!k[0].s) return E(6000, 7_054);
        const slot = d[0], beat = d.readUInt32LE(1), code = d[5], arg = d[6], salt = d.subarray(7, 23);
        const g = this.gateErr(a.data); if (g) return E(g, 7_054);
        if (beat !== a.data.readUInt32LE(ARENA.BEAT)) return E(6101, 7_054);
        const o = INPUT.RING + INPUT.REC * (beat % 8);
        if (!(inp.data.readUInt32LE(o) === beat && inp.data[o + 38] >= 1)) return E(6106, 7_054);
        if (inp.data[o + 38] === 2) return E(6109, 7_054);
        const elig = a.data.readUInt16LE(ARENA.ELIG), cm = a.data.readUInt16LE(ARENA.COMMIT_MASK);
        if ((cm & elig) !== elig && this.slot() < Number(a.data.readBigUInt64LE(ARENA.DEADLINE_SLOT))) return E(6108, 7_054);
        const arena = new PublicKey(k[1].key).toBuffer(), match = a.data.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32);
        if (!commitment(arena, match, slot, beat, code, (arg << 24) >> 24, salt).equals(inp.data.subarray(o + 4, o + 36))) return E(6107, 7_054);
        inp.data[o + 36] = code; inp.data[o + 37] = arg; inp.data[o + 38] = 2;
        a.data.writeUInt16LE(a.data.readUInt16LE(ARENA.REVEAL_MASK) | (1 << slot), ARENA.REVEAL_MASK);
        return ok(7_054);
      }
      case "advance_beat": {
        const a = acc(1); if (!a) return E(6025);
        if (!k[0].s) return E(6000);
        const beat = d.readUInt32LE(0);
        if (this.o.version === "1.2") { const dq = k[3 + 5 + N]; if (!dq || dq.key !== this.pdas.drops(new PublicKey(k[1].key)).toBase58()) return E(6114, 20_000); }
        const g = this.gateErr(a.data); if (g) return E(g, 20_000);
        if (beat !== a.data.readUInt32LE(ARENA.BEAT)) return E(6101, 20_000);
        const w = this.get(this.pdas.world(new PublicKey(k[1].key)))!;
        if (a.data[ARENA.GATE_REACHED] !== 1 || w.data[WORLD.PART_PENDING] !== 0) return E(6110, 20_000);
        if (w.data[WORLD.PHASE] >= DIRECTOR.DONE) return E(6112, 20_000);
        const elig = a.data.readUInt16LE(ARENA.ELIG), rm = a.data.readUInt16LE(ARENA.REVEAL_MASK);
        const live = beat >= this.o.rushFrom ? elig : 0;
        const expired = this.slot() >= Number(a.data.readBigUInt64LE(ARENA.DEADLINE_SLOT));
        if ((live & rm) !== live && !expired) return E(6111, 30_000);
        let auto = 0;
        const arenaKey = new PublicKey(k[1].key);
        for (let s = 0; s < N; s++) {
          const inp = this.get(this.pdas.input(arenaKey, s))!, o = INPUT.RING + INPUT.REC * (beat % 8);
          const rev = inp.data.readUInt32LE(o) === beat && inp.data[o + 38] === 2;
          const [c, g2] = (live >> s) & 1 && rev ? [inp.data[o + 36], inp.data[o + 37]] : AUTO;
          if ((live >> s) & 1 && !rev) auto |= 1 << s;
          a.data[ARENA.CUR_INTENTS + 2 * s] = c; a.data[ARENA.CUR_INTENTS + 2 * s + 1] = g2;
        }
        a.data.writeUInt16LE(live, ARENA.LIVE); a.data.writeUInt16LE(auto, ARENA.AUTO);
        a.data[ARENA.GATE_REACHED] = 0;
        a.data.writeUInt32LE(beat + 1, ARENA.BEAT);
        a.data.writeUInt16LE(0, ARENA.COMMIT_MASK); a.data.writeUInt16LE(0, ARENA.REVEAL_MASK);
        a.data.writeBigUInt64LE(BigInt(this.slot()), ARENA.BEAT_OPEN_SLOT);
        a.data.writeBigUInt64LE(BigInt(this.slot() + a.data.readUInt32LE(ARENA.WINDOW_SLOTS)), ARENA.DEADLINE_SLOT);
        if (this.o.version === "1.2") this.econ.onAdvance(a.data, k[1].key, k[3 + 5 + N]?.key); // G-5 drop_cut
        this.prog.set(k[1].key, { beat, target: gateTick(this.o.fixture, beat), markTick: w.data.readUInt32LE(WORLD.TICK) });
        return ok(32_000);
      }
      case "crank": {
        const a = acc(0), w = acc(1), m = acc(3); if (!a || !w || !m) return ok(10_833);
        if (a.data[ARENA.GATE_MODE] === 1 && (!k[0].w || (this.o.version === "1.2" && (!k[1].w || !k[2].w || !k[3].w)))) { w.data[WORLD.LAST_CODE] = 3; return ok(10_833); }
        // review M1 (final program): the EventLog must be this arena's (["ev", arena]), else a BAD_ACCOUNTS no-op
        if (this.o.version === "1.2" && k[2].key !== this.pdas.evlog(new PublicKey(k[0].key)).toBase58()) { w.data[WORLD.LAST_CODE] = 3; return ok(10_833); }
        // the program's order (gate.rs tick_inner_gated): arena not RUNNING → NOT_RUNNING (nothing written); then an
        // Aborted Match → NOT_RUNNING and (v1.2 P6) over = 2
        if (a.data[ARENA.STATUS] !== ARENA_STATUS.RUNNING) { w.data[WORLD.LAST_CODE] = 2; return ok(10_833); }
        if (m.data[MATCH.STATUS] === 6) { w.data[WORLD.LAST_CODE] = 2; if (this.o.version === "1.2") a.data[ARENA.OVER] = 2; return ok(10_833); }
        if (a.data[ARENA.GATE_REACHED] === 1 && w.data[WORLD.PART_PENDING] === 0) { w.data[WORLD.LAST_CODE] = 5; return ok(10_833); }
        if (this.faults.stall) return ok(10_833);
        const budget = d.readUInt32LE(0);
        const p = this.prog.get(k[0].key);
        if (!p) return ok(10_833);
        const from = w.data.readUInt32LE(WORLD.TICK);
        // G-5 + v1.2 P1: part 0 of the beat's first tick takes in the drops up to drop_cut; without the DropQueue at
        // index 21 while the cut is ahead of the World, the crank is a BAD_ACCOUNTS no-op
        if (from === p.markTick && w.data[WORLD.PART_PENDING] === 0 && !this.econ.onFirstTick(a.data, k[0].key, k[21]?.key, p.beat, from)) { w.data[WORLD.LAST_CODE] = 3; return ok(10_833); }
        let tick = from;
        const fits = this.faults.heavy.get(tick);
        if (fits !== undefined) {
          if (fits === 0 || budget > fits) return { err: "ComputationalBudgetExceeded", cu: cuLeft + 1 };
          // a heavy tick finishes in two parts at a low enough budget
          if (w.data[WORLD.PART_PENDING] === 0) { w.data[WORLD.PART_PENDING] = 1; return ok(1_300_000); }
          w.data[WORLD.PART_PENDING] = 0;
          this.faults.heavy.delete(tick);
          tick++;
        } else {
          tick = Math.min(p.target, tick + this.o.ticksPerCrank);
          // never step over a heavy tick: stop at its start
          for (const h of this.faults.heavy.keys()) if (h > from && h < tick) tick = h;
        }
        w.data.writeUInt32LE(tick, WORLD.TICK);
        if (tick >= p.target) this.gate(a.data, w.data, p.beat);
        return ok(400_000);
      }
      case "end_sim": {
        const a = acc(1); if (!a) return E(6025);
        if (!authOk(a.data)) return E(6000);
        const w = this.get(this.pdas.world(new PublicKey(k[1].key)))!;
        if (a.data[ARENA.STATUS] !== ARENA_STATUS.RUNNING || w.data[WORLD.PHASE] < DIRECTOR.DONE) return E(6025);
        a.data[ARENA.STATUS] = ARENA_STATUS.DONE;
        const m = this.get(new PublicKey(a.data.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32)));
        if (m) { m.data[MATCH.STATUS] = 5; m.data[MATCH.CHAMPION] = this.o.champion; this.econ.onEnd(m.data, this.o.champion); }
        return ok(50_000);
      }
      case "abort_match": {
        const m = acc(2); if (!m || !k[0].s) return E(6000);
        if (m.data[MATCH.STATUS] >= 5) return E(6016);
        m.data[MATCH.STATUS] = 6;
        return ok(10_000);
      }
      case "abort_arena": {
        const a = acc(1); if (!a) return E(6025);
        if (!authOk(a.data)) return E(6000);
        a.data[ARENA.STATUS] = ARENA_STATUS.ABORTED;
        if (this.o.version === "1.2" && a.data[ARENA.GATE_MODE] === 1) a.data[ARENA.OVER] = 2; // final program: abort_arena sets over itself
        return ok(10_000);
      }
      case "finalize_match": {
        const m = acc(2); if (!m || !k[0].s) return E(6000);
        if (m.data[MATCH.STATUS] < 5) return E(6002);
        if (m.owner !== DELEGATION_PROGRAM.toBase58()) return E(6016);
        if (this.mx.get(k[2].key)!.undelegating) return E(3007); // already undelegating (the rollup's view: not ours any more)
        // P5 0.5 (MATCH_ECON) and W3c (a Completed GATED match): the receipt must be written first
        const re = this.econ.finalizeErr(m.data, this.o.w3c && (m.data[MATCH.EXT + 2] & XFLAG.GATED) !== 0); if (re) return E(re);
        this.undelegate(k[2].key);
        return ok(60_000);
      }
      case "finalize_match_action": {
        const m = acc(2); if (!m || !k[0].s) return E(6000);
        if (m.data[MATCH.STATUS] < 5) return E(6002);
        if (m.owner !== DELEGATION_PROGRAM.toBase58()) return E(6016);
        if (k[3]?.key !== this.pdas.escrowAuth().toBase58()) return E(6000);
        if (this.mx.get(k[2].key)!.undelegating) return E(3007);
        const re = this.econ.finalizeErr(m.data, this.o.w3c && (m.data[MATCH.EXT + 2] & XFLAG.GATED) !== 0); if (re) return E(re);
        // the Magic Action mints item 13 (the vault Crown) as it undelegates; `actionMintFails` = it did not (retry path)
        const me = this.mx.get(k[2].key)!;
        this.undelegate(k[2].key);
        me.actionMint = !this.faults.actionMintFails;
        return ok(140_000);
      }
      case "tick": return ok(10_000);
    }
  }

  /** tests: the Match is being undelegated by someone else's finalize (the next finalize answers 3007) */
  markUndelegating(mk: string) { this.mx.get(mk)!.undelegating = true; }
  /** finalize: the Match is undelegating from now on; it reaches Solana after undelegateMs unless the commit fails
   * (`undelegationFails`, the R5 dry runs' missing committor) */
  private undelegate(mk: string) {
    const me = this.mx.get(mk)!;
    me.undelegating = true;
    if (!this.faults.undelegationFails) me.undelegateAt = Date.now() + this.o.undelegateMs;
  }

  /** A forced VRF seed (the gateway's `seed`, local / mock only). */
  forcedSeed: Buffer | null = null;

  private gateErr(a: Buffer): number | 0 {
    if (a[ARENA.GATE_MODE] !== 1 || a[ARENA.STATUS] !== ARENA_STATUS.RUNNING) return 6100;
    if (this.o.version === "1.2" && a[ARENA.OVER] !== 0) return 6112;
    return 0;
  }

  private setWorld(w: Buffer, bytes: Buffer, tick: number, phase: number) {
    w.writeUInt32LE(bytes.length, WORLD.LEN);
    bytes.copy(w, WORLD.BYTES);
    w.writeUInt32LE(tick, WORLD.TICK);
    w[WORLD.PHASE] = phase;
    w[WORLD.ROUND_PHASE] = DIRECTOR.RUSH;
  }

  private gate(a: Buffer, w: Buffer, beat: number) {
    const f = this.o.fixture;
    const last = beat + 1 >= f.worlds.length - 1;
    this.setWorld(w, f.worlds[Math.min(beat + 1, f.worlds.length - 1)], w.readUInt32LE(WORLD.TICK), last ? DIRECTOR.DONE : 1);
    w[WORLD.PART_PENDING] = 0;
    a[ARENA.GATE_REACHED] = 1;
    a.writeUInt32LE(w.readUInt32LE(WORLD.TICK), ARENA.GATE_TICK);
    a.writeUInt16LE(a.readUInt16LE(ARENA.AGENT_MASK), ARENA.ELIG);
    // sim::mirror_match: the Match and the WorldAcc mirrors follow the scripted director (emulator/econ.ts planState)
    this.econ.mirror(this.pdas.arena(a[ARENA.ID]).toBase58(), a, w, this.get(new PublicKey(a.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32)))?.data, beat);
    if (this.o.version === "1.2") {
      const dl = Math.max(Number(a.readBigUInt64LE(ARENA.DEADLINE_SLOT)), this.slot() + a.readUInt32LE(ARENA.WINDOW_SLOTS));
      a.writeBigUInt64LE(BigInt(dl), ARENA.DEADLINE_SLOT);
      if (last) a[ARENA.OVER] = 1;
    }
    this.prog.delete(new PublicKey(this.keyOfArena(a)).toBase58());
  }
  private keyOfArena(a: Buffer) { return this.pdas.arena(a[ARENA.ID]).toBuffer(); }
}
