// Raw instruction builders for the Arena program (no Anchor client: the discriminator is sha256("global:<name>")[..8]
// and the arguments are Borsh, as tools/arena-w3/run-gated.ts and crates/rush-core-sbf-check/tests/gated.rs build them).
// Account lists follow docs/arena/interfaces/fall_rush_arena.json and program-gated.md §4.
// The v1.2-P seam (program-gated.md v1.2, cp/b-program): `advance_beat` takes the DropQueue PDA, the crank needs World /
// EventLog / Match writable (already so here). `join_agent(slot, wallet, callsign)` + the Match account is the W3c
// build only (cp/e-settle), a separate switch (`ProgramIx.w3c`).
import { PublicKey, TransactionInstruction, ComputeBudgetProgram, SystemProgram } from "@solana/web3.js";
import type { AccountMeta } from "@solana/web3.js";
import { createHash } from "node:crypto";
import { N } from "./layout.ts";

export const ARENA_PROGRAM_ID = new PublicKey("7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4");
export const DELEGATION_PROGRAM = new PublicKey("DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh");
export const MAGIC_PROGRAM = new PublicKey("Magic11111111111111111111111111111111111111");
export const MAGIC_CONTEXT = new PublicKey("MagicContext1111111111111111111111111111111");
export const VRF_PROGRAM = new PublicKey("Vrf1RNUjXmQGjmQrQLvJHs9SNkvDJEsRVFPkfSQUwGz");
export const SLOT_HASHES = new PublicKey("SysvarS1otHashes111111111111111111111111111");
export const COMPUTE_BUDGET = ComputeBudgetProgram.programId;

export type ProgramVersion = "1.1" | "1.2";

export const disc = (name: string) => createHash("sha256").update(`global:${name}`).digest().subarray(0, 8);
const W = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: false, isWritable: true });
const R = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: false, isWritable: false });
const S = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: true, isWritable: false });
const SW = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: true, isWritable: true });
export const u8 = (v: number) => Buffer.from([v & 0xff]);
export const u32 = (v: number) => { const b = Buffer.alloc(4); b.writeUInt32LE(v >>> 0); return b; };

export const IX_NAMES = [
  "finalize_match_action", "create_match", "delegate_match", "open_lobby", "request_deal", "set_gate", "join_agent", "start_sim", "start_final",
  "commit_intent", "reveal_intent", "advance_beat", "crank", "tick", "end_sim", "abort_match", "abort_arena", "finalize_match",
] as const;
export type IxName = (typeof IX_NAMES)[number];
/** discriminator (hex) → instruction name (the emulator's dispatch, log decoding) */
export const IX_BY_DISC = new Map<string, IxName>(IX_NAMES.map((n) => [disc(n).toString("hex"), n]));

export class Pdas {
  readonly program: PublicKey;
  constructor(program: PublicKey = ARENA_PROGRAM_ID) { this.program = program; }
  private of(seeds: (Buffer | Uint8Array)[], prog = this.program) { return PublicKey.findProgramAddressSync(seeds, prog)[0]; }
  config() { return this.of([Buffer.from("config")]); }
  arena(id: number) { return this.of([Buffer.from("arena"), Buffer.from([id])]); }
  world(arena: PublicKey) { return this.of([Buffer.from("world"), arena.toBuffer()]); }
  evlog(arena: PublicKey) { return this.of([Buffer.from("ev"), arena.toBuffer()]); }
  input(arena: PublicKey, slot: number) { return this.of([Buffer.from("in"), arena.toBuffer(), Buffer.from([slot])]); }
  drops(arena: PublicKey) { return this.of([Buffer.from("drops"), arena.toBuffer()]); }
  match(matchId: Uint8Array) { return this.of([Buffer.from("match"), Buffer.from(matchId)]); }
  /** `["market", [arena id], [k]]` (econ.rs: the arena's number, not its key) */
  market(id: number, k: number) { return this.of([Buffer.from("market"), Buffer.from([id]), Buffer.from([k])]); }
  /** W3c: the ArenaVault PDA `["vault", arena]` (owns agent Crowns; never created) */
  vault(arena: PublicKey) { return this.of([Buffer.from("vault"), arena.toBuffer()]); }
  crown(m: PublicKey) { return this.of([Buffer.from("crown"), m.toBuffer()]); }
  treasury() { return this.of([Buffer.from("treasury")]); }
  assets() { return this.of([Buffer.from("assets")]); }
  escrowAuth() { return this.of([Buffer.from("escrow_auth")]); }
  identity() { return this.of([Buffer.from("identity")]); }
  buffer(m: PublicKey) { return this.of([Buffer.from("buffer"), m.toBuffer()]); }
  delegationRecord(m: PublicKey) { return this.of([Buffer.from("delegation"), m.toBuffer()], DELEGATION_PROGRAM); }
  delegationMetadata(m: PublicKey) { return this.of([Buffer.from("delegation-metadata"), m.toBuffer()], DELEGATION_PROGRAM); }
}

/** The accounts of one arena (all derived; the maps come from the Arena account). */
export interface ArenaKeys { id: number; arena: PublicKey; world: PublicKey; evlog: PublicKey; drops: PublicKey; markets: PublicKey[]; inputs: PublicKey[]; maps: PublicKey[] }

export function arenaKeys(p: Pdas, id: number, maps: PublicKey[]): ArenaKeys {
  const arena = p.arena(id);
  return { id, arena, world: p.world(arena), evlog: p.evlog(arena), drops: p.drops(arena), markets: Array.from({ length: 5 }, (_, k) => p.market(id, k)), inputs: Array.from({ length: N }, (_, s) => p.input(arena, s)), maps };
}

export class ProgramIx {
  readonly p: Pdas;
  readonly version: ProgramVersion;
  /** the W3c build (cp/e-settle): join_agent gains `callsign` + the Match account. v1.2-P keeps the v1.1 signature. */
  readonly w3c: boolean;
  constructor(p: Pdas, version: ProgramVersion = "1.2", w3c = true) { this.p = p; this.version = version; this.w3c = w3c; }
  private ix(name: IxName, keys: AccountMeta[], ...data: Buffer[]) {
    return new TransactionInstruction({ programId: this.p.program, keys, data: Buffer.concat([disc(name), ...data]) });
  }

  // ---------------------------------------------------------------- Solana (base layer)
  createMatch(authority: PublicKey, matchId: Uint8Array, rosterHash: Uint8Array, players = N) {
    return this.ix("create_match", [SW(authority), W(this.p.config()), W(this.p.match(matchId)), R(SystemProgram.programId)], Buffer.from(matchId), Buffer.from(rosterHash), u8(players));
  }
  delegateMatch(authority: PublicKey, matchId: Uint8Array, validator: PublicKey) {
    const m = this.p.match(matchId);
    return this.ix("delegate_match", [SW(authority), R(this.p.config()), W(this.p.buffer(m)), W(this.p.delegationRecord(m)), W(this.p.delegationMetadata(m)), W(m), R(this.p.program), R(DELEGATION_PROGRAM), R(SystemProgram.programId), R(validator)], Buffer.from(matchId));
  }

  // ---------------------------------------------------------------- rollup: set-up
  openLobby(authority: PublicKey, a: ArenaKeys, m: PublicKey) {
    return this.ix("open_lobby", [S(authority), W(a.arena), R(a.world), ...a.inputs.map(W)], m.toBuffer());
  }
  requestDeal(authority: PublicKey, m: PublicKey, oracleQueue: PublicKey) {
    return this.ix("request_deal", [SW(authority), R(this.p.config()), W(m), W(oracleQueue), R(this.p.identity()), R(VRF_PROGRAM), R(SLOT_HASHES), R(SystemProgram.programId)]);
  }
  setGate(authority: PublicKey, a: ArenaKeys, mode: number, windowMs: number) {
    return this.ix("set_gate", [S(authority), W(a.arena)], u8(mode), u32(windowMs));
  }
  /** v1.1 / v1.2-P: (slot, wallet), 5 accounts; W3c: (slot, wallet, callsign[32]) + the Match account (writable). */
  joinAgent(authority: PublicKey, a: ArenaKeys, slot: number, seat: PublicKey, wallet: PublicKey, m: PublicKey, callsign?: Uint8Array) {
    const keys = [S(authority), W(a.arena), W(a.inputs[slot]), R(seat), R(this.p.program)];
    if (!this.w3c) return this.ix("join_agent", keys, u8(slot), wallet.toBuffer());
    const cs = Buffer.alloc(32);
    if (callsign) Buffer.from(callsign).copy(cs, 0, 0, 32);
    return this.ix("join_agent", [...keys, W(m)], u8(slot), wallet.toBuffer(), cs);
  }
  /** The gated starts (W3c, review M2): remaining `drop_queue, market_0 … market_4` (else BadDropQueue 6114), so a
   * Completed match can always get its receipt. */
  private econTail(a: ArenaKeys) { return this.w3c ? [R(a.drops), ...a.markets.map(R)] : []; }
  startSim(authority: PublicKey, a: ArenaKeys, m: PublicKey) {
    return this.ix("start_sim", [S(authority), W(a.arena), W(a.world), W(m), R(a.maps[4]), ...this.econTail(a)]);
  }
  startFinal(authority: PublicKey, a: ArenaKeys, m: PublicKey, slots: [number, number, number]) {
    return this.ix("start_final", [S(authority), W(a.arena), W(a.world), W(m), R(a.maps[4]), ...this.econTail(a)], Buffer.from(slots));
  }

  // ---------------------------------------------------------------- rollup: per beat
  commitIntent(seat: PublicKey, a: ArenaKeys, slot: number, beat: number, commit: Uint8Array) {
    return this.ix("commit_intent", [S(seat), W(a.arena), W(a.inputs[slot]), R(this.p.program)], u8(slot), u32(beat), Buffer.from(commit));
  }
  revealIntent(payer: PublicKey, a: ArenaKeys, slot: number, beat: number, code: number, arg: number, salt: Uint8Array) {
    return this.ix("reveal_intent", [S(payer), W(a.arena), W(a.inputs[slot])], u8(slot), u32(beat), u8(code), u8(arg), Buffer.from(salt));
  }
  advanceBeat(payer: PublicKey, a: ArenaKeys, beat: number) {
    const keys = [S(payer), W(a.arena), R(a.world), ...a.maps.map(R), ...a.inputs.map(R)];
    if (this.version === "1.2") keys.push(R(a.drops)); // P2: required, whether or not it exists
    return this.ix("advance_beat", keys, u32(beat));
  }
  /** The tick account list (program-gated.md §4: arena, world, event log, match writable; maps, inputs; drop queue
   * at index 21). The DropQueue is passed in both versions (optional in v1.1, needed by a v1.2 first-tick crank). */
  crank(a: ArenaKeys, m: PublicKey, budget: number) {
    return this.ix("crank", [W(a.arena), W(a.world), W(a.evlog), W(m), ...a.maps.map(R), ...a.inputs.map(R), R(a.drops)], u32(budget));
  }

  // ---------------------------------------------------------------- rollup: the end
  endSim(authority: PublicKey, a: ArenaKeys) { return this.ix("end_sim", [S(authority), W(a.arena), R(a.world)]); }
  abortArena(authority: PublicKey, a: ArenaKeys) { return this.ix("abort_arena", [S(authority), W(a.arena), R(a.world)]); }
  abortMatch(authority: PublicKey, m: PublicKey, reason: number) { return this.ix("abort_match", [S(authority), R(this.p.config()), W(m)], u8(reason)); }
  /** finalize with the Magic Action (W3c: mints the vault Crown, item 13, as it undelegates), as run-gated.ts f746af6 */
  finalizeMatchAction(authority: PublicKey, m: PublicKey) {
    return this.ix("finalize_match_action", [SW(authority), R(this.p.config()), W(m), R(this.p.escrowAuth()), R(MAGIC_PROGRAM), W(MAGIC_CONTEXT)]);
  }
  finalizeMatch(authority: PublicKey, m: PublicKey) {
    return this.ix("finalize_match", [SW(authority), R(this.p.config()), W(m), R(MAGIC_PROGRAM), W(MAGIC_CONTEXT)]);
  }
}

export const cuLimit = (units: number) => ComputeBudgetProgram.setComputeUnitLimit({ units });

/** Commitment (program-gated.md §3): sha256("fallrush-arena-intent-v1" ‖ arena ‖ match ‖ slot ‖ beat LE ‖ code ‖ arg ‖ salt). */
export function commitment(arena: Uint8Array, match: Uint8Array, slot: number, beat: number, code: number, arg: number, salt: Uint8Array): Buffer {
  return createHash("sha256").update("fallrush-arena-intent-v1").update(arena).update(match).update(u8(slot)).update(u32(beat)).update(u8(code)).update(u8(arg)).update(salt).digest();
}
