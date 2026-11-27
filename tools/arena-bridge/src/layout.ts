// Account layouts of the Arena build (docs/arena/interfaces/program-gated.md v1.1 §2; v1.2 adds `over` at 1560).
// Offsets include the 8-byte Anchor discriminator. Cross-checked against the gateway's `src/chain/rpc.rs` (`off`),
// tools/arena-w3/run-gated.ts and tools/keeper/lib.ts `decodeWorld`; `test/layout.test.ts` pins them.

export const N = 12;

export const ARENA = {
  LEN: 1_624,
  AUTHORITY: 8,
  MATCH_ACCOUNT: 40,
  MAPS: 72, // 5 × 32: deal map ids 0..3, then the lobby
  OWNERS: 232,
  WALLETS: 616,
  INPUTS: 1_000,
  ID: 1_408,
  STATUS: 1_409,
  HUMAN_MASK: 1_412,
  SLOT_MS: 1_426,
  // ArenaGate tail
  GATE_MODE: 1_432,
  GATE_REACHED: 1_433,
  AGENT_MASK: 1_434,
  BEAT: 1_436,
  GATE_TICK: 1_440,
  WINDOW_SLOTS: 1_444,
  DEADLINE_SLOT: 1_448,
  COMMIT_MASK: 1_456,
  REVEAL_MASK: 1_458,
  ELIG: 1_460,
  LIVE: 1_462,
  AUTO: 1_464,
  DROP_CUT: 1_466,
  /** v1.2 CP-07: DropQueue.count announced at the last advance (enters the World one beat later) */
  DROP_NEXT: 1_467,
  CUR_INTENTS: 1_468,
  BEAT_OPEN_SLOT: 1_520,
  /** v1.2 (P6): 0 running, 1 DONE reached by the gated tick, 2 a crank saw the Match Aborted */
  OVER: 1_560,
} as const;

export const ARENA_STATUS = { IDLE: 0, LOBBY: 1, RUNNING: 2, DONE: 3, ABORTED: 4 } as const;

export const WORLD = {
  LEN_TOTAL: 2_256,
  ARENA: 8,
  TICK: 128,
  LEN: 132,
  PART_PENDING: 136,
  PARTS: 137,
  PHASE: 138, // director phase
  ROUND: 139,
  LAST_CODE: 141,
  CORE_VERSION: 142,
  ROUND_PHASE: 199,
  BYTES: 208,
} as const;

export const DIRECTOR = { RUSH: 3, DONE: 11 } as const;

export const INPUT = { LEN: 568, OWNER: 8, RING: 248, REC: 40 } as const;

export const MATCH = {
  MATCH_ID: 10,
  STATUS: 26,
  FLAGS: 27,
  PLAYER_COUNT: 128,
  CURRENT_ROUND: 129,
  VRF_SEED: 170,
  CHAMPION: 294,
  RECEIPT: 295,
  /** Receipt.wallets (claim keys of agent seats on a W3c GATED match) */
  RECEIPT_WALLETS: 295 + 209,
  RECEIPT_CROWN: 295 + 177,
  /** W3c receipt extension in Receipt._reserved: [0..2] agent_mask · [2] xflags · [4..36] arena · [36..228] id16 × 12 */
  EXT: 295 + 801,
  LEN: 1_408,
} as const;

export const MATCH_STATUS = ["created", "dealing", "dealt", "roundActive", "roundResolved", "completed", "aborted"] as const;
export type MatchStatus = (typeof MATCH_STATUS)[number];

export const DROPS = { MATCH: 40, COUNT: 92, BUYS: 96, BUY: 40, KIND: 36 } as const;

const u16 = (b: Uint8Array, o: number) => b[o] | (b[o + 1] << 8);
const u32 = (b: Uint8Array, o: number) => (b[o] | (b[o + 1] << 8) | (b[o + 2] << 16)) + b[o + 3] * 0x1000000;
const u64 = (b: Uint8Array, o: number) => Number(Buffer.from(b.buffer, b.byteOffset, b.byteLength).readBigUInt64LE(o));

export interface ArenaView {
  authority: Uint8Array;
  matchAccount: Uint8Array;
  maps: Uint8Array[];
  inputs: Uint8Array[];
  owners: Uint8Array[];
  id: number;
  status: number;
  humanMask: number;
  slotMs: number;
  gateMode: number;
  gateReached: boolean;
  agentMask: number;
  beat: number;
  gateTick: number;
  windowSlots: number;
  deadlineSlot: number;
  commitMask: number;
  revealMask: number;
  elig: number;
  live: number;
  auto: number;
  dropCut: number;
  dropNext: number;
  curIntents: Uint8Array; // 24 bytes
  over: number;
}

const keyAt = (b: Uint8Array, o: number) => b.slice(o, o + 32);

export function decodeArena(b: Uint8Array): ArenaView {
  if (b.length < ARENA.LEN) throw new Error(`Arena account too short (${b.length} < ${ARENA.LEN})`);
  return {
    authority: keyAt(b, ARENA.AUTHORITY),
    matchAccount: keyAt(b, ARENA.MATCH_ACCOUNT),
    maps: Array.from({ length: 5 }, (_, i) => keyAt(b, ARENA.MAPS + 32 * i)),
    owners: Array.from({ length: N }, (_, i) => keyAt(b, ARENA.OWNERS + 32 * i)),
    inputs: Array.from({ length: N }, (_, i) => keyAt(b, ARENA.INPUTS + 32 * i)),
    id: b[ARENA.ID],
    status: b[ARENA.STATUS],
    humanMask: u16(b, ARENA.HUMAN_MASK),
    slotMs: b[ARENA.SLOT_MS],
    gateMode: b[ARENA.GATE_MODE],
    gateReached: b[ARENA.GATE_REACHED] === 1,
    agentMask: u16(b, ARENA.AGENT_MASK),
    beat: u32(b, ARENA.BEAT),
    gateTick: u32(b, ARENA.GATE_TICK),
    windowSlots: u32(b, ARENA.WINDOW_SLOTS),
    deadlineSlot: u64(b, ARENA.DEADLINE_SLOT),
    commitMask: u16(b, ARENA.COMMIT_MASK),
    revealMask: u16(b, ARENA.REVEAL_MASK),
    elig: u16(b, ARENA.ELIG),
    live: u16(b, ARENA.LIVE),
    auto: u16(b, ARENA.AUTO),
    dropCut: b[ARENA.DROP_CUT],
    dropNext: b[ARENA.DROP_NEXT],
    curIntents: b.slice(ARENA.CUR_INTENTS, ARENA.CUR_INTENTS + 2 * N),
    over: b[ARENA.OVER],
  };
}

export interface WorldView {
  tick: number;
  partPending: number;
  phase: number;
  round: number;
  roundPhase: number;
  lastCode: number;
  coreVersion: number;
  bytes: Uint8Array;
}

export function decodeWorldAcc(b: Uint8Array): WorldView {
  if (b.length < WORLD.BYTES) throw new Error("WorldAcc too short");
  const n = u32(b, WORLD.LEN);
  return {
    tick: u32(b, WORLD.TICK),
    partPending: b[WORLD.PART_PENDING],
    phase: b[WORLD.PHASE],
    round: b[WORLD.ROUND],
    roundPhase: b[WORLD.ROUND_PHASE],
    lastCode: b[WORLD.LAST_CODE],
    coreVersion: u16(b, WORLD.CORE_VERSION),
    bytes: b.slice(WORLD.BYTES, WORLD.BYTES + n),
  };
}

/** The progress key of a crank loop: changes whenever a crank did work. */
export const progressKey = (w: WorldView) => `${w.tick}:${w.partPending}`;

export interface IntentRec { beat: number; commit: Uint8Array; code: number; arg: number; state: number }

/** The intent ring record of beat `beat` (index beat % 8), or null when the slot holds another beat. */
export function ringRec(input: Uint8Array, beat: number): IntentRec | null {
  const o = INPUT.RING + INPUT.REC * (beat % 8);
  if (input.length < o + INPUT.REC) return null;
  const r = { beat: u32(input, o), commit: input.slice(o + 4, o + 36), code: input[o + 36], arg: (input[o + 37] << 24) >> 24, state: input[o + 38] };
  return r.beat === beat && r.state >= 1 ? r : null;
}

export interface MatchView { status: MatchStatus; flags: number; vrfSeed: Uint8Array; champion: number; currentRound: number }

export function decodeMatch(b: Uint8Array): MatchView {
  if (b.length < MATCH.RECEIPT) throw new Error("Match account too short");
  return { status: MATCH_STATUS[b[MATCH.STATUS]] ?? "created", flags: b[MATCH.FLAGS], vrfSeed: b.slice(MATCH.VRF_SEED, MATCH.VRF_SEED + 32), champion: b[MATCH.CHAMPION], currentRound: b[MATCH.CURRENT_ROUND] };
}

/** The DropQueue purchases' kinds, in order. */
export function dropKinds(b: Uint8Array | null): number[] {
  if (!b || b.length < DROPS.BUYS) return [];
  const n = Math.min(8, b[DROPS.COUNT]);
  return Array.from({ length: n }, (_, i) => b[DROPS.BUYS + DROPS.BUY * i + DROPS.KIND]);
}

export function maskBits(mask: number): number[] {
  const out: number[] = [];
  for (let s = 0; s < N; s++) if ((mask >> s) & 1) out.push(s);
  return out;
}

/** Receipt flags (econ::rflag) and the W3c extension's xflags (program-gated.md v1.2 §12). */
export const RFLAG = { WRITTEN: 1, CAPSULE_SEED: 2, CROWN_MINTED: 4, MARKETS: 8, NO_CROWN: 16 } as const;
export const XFLAG = { VAULT: 1, CLAIMED: 2, BOUND: 4, GATED: 8 } as const;
