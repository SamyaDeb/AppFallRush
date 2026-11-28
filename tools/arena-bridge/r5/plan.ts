// A6 (doc 19 Phase F step 1): the devnet deploy + set-up as data. Every transaction setup.ts sends (and the deploy and
// the bridge's per-match Solana transactions around it), in order, with its signer ROLES (never keys), the accounts it
// creates, their rent and the fees; then the peak / locked / refundable / spent totals per role. Pure: no RPC, no
// keys, no side effects at import. setup.ts takes its account list and constants from here, so the plan and the
// set-up cannot drift apart. CLI (read-only; `--rent rpc` asks getMinimumBalanceForRentExemption, nothing else):
//   node r5/plan.ts [--so-bytes N | --so <path>] [--max-len 1500000] [--arenas 1,2] [--matches 10]
//                   [--rent offline|rpc|file:<json>] [--rpc <url>] [--save-rent <json>] [--json]
//                   [--check deployer=<lamports>,game-authority=<lamports>]
// `--check` exits 4 when a role's balance is below its peak (scripts/a6-devnet.sh --execute stops on it).
// `node r5/plan.ts --so-check <.so>` exits 3 unless the .so is an Arena build (soProblems).
import { createHash } from "node:crypto";
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { PublicKey } from "@solana/web3.js";
import { ARENA, INPUT, MATCH, N, WORLD } from "../src/layout.ts";
import { CHIPS, COMMIT_FEE_LAMPORTS, DQ, ECON_ACCOUNTS, MARKET, MARKETS, rentExempt } from "../src/markets.ts";

export const ROOT = new URL("../../../", import.meta.url).pathname;
export const MAP_STEMS = ["BlockPartyDash", "GooTower", "StarScramble", "CrumbleShelf", "Lobby"]; // Arena::maps order
/** upload_map_chunk payload per transaction (setup.ts) */
export const MAP_CHUNK = 900;
/** map account = 80 B header (sim::MAP_HDR) + the blob */
export const MAP_HDR = 80;
/** init_input instructions per transaction (setup.ts) */
export const INPUT_PER_TX = 4;

/** Account sizes (bytes, with the 8-byte discriminator), each from the program or the bridge's pinned layouts. */
export const SIZE = {
  /** state.rs GameConfig: 1+1+32+32+2+32+2+32+1+8 = 143 (+8) */
  config: 8 + 143,
  arena: ARENA.LEN, // 1,624: Arena + ArenaGate tail (sim.rs ARENA_SPACE, arena build)
  world: WORLD.LEN_TOTAL, // 2,256
  /** sim.rs EventLog: arena 32 + head 4 + pad 4 + 400 × EvE 16 (+8) */
  evlog: 8 + 40 + 400 * 16,
  input: INPUT.LEN, // 568: InputBuf + the 8-record intent ring (gate.rs RING_END)
  market: MARKET.LEN, // 3,288 (econ.rs: 8 + 3,280)
  drops: DQ.LEN, // 416 (econ.rs: 8 + 408)
  match: MATCH.LEN, // 1,408
  chips: CHIPS.LEN, // 104
  /** magicblock-delegation-program-api 3.1.0 DelegationRecord: 8 + 32 + 32 + 8 + 8 + 8 */
  delegationRecord: 96,
  /** upgradeable loader: Program 36, ProgramData header 45, Buffer header 37 */
  program: 36,
  programDataHdr: 45,
  bufferHdr: 37,
} as const;

/** DelegationMetadata (delegation program api 3.1.0): disc 8 + last_commit_id 8 + requester 1 + seeds (Borsh
 * Vec<Vec<u8>>) + rent_payer 32. Seeds as the program's delegate_sim passes them (no bump). */
export const metadataSize = (seedLens: number[]) => 8 + 8 + 1 + 4 + seedLens.reduce((a, l) => a + 4 + l, 0) + 32;

/** delegate_sim kinds and the accounts of one arena, in setup.ts order: arena, world, event log, 12 inputs, then the
 * econ accounts (5 Markets, the DropQueue). `seeds` = the PDA seed lengths (ix.ts Pdas). */
export interface Deleg { kind: number; slot: number; name: string; bytes: number; seeds: number[] }
export function delegations(): Deleg[] {
  return [
    { kind: 0, slot: 0, name: "arena", bytes: SIZE.arena, seeds: [5, 1] },
    { kind: 1, slot: 0, name: "world", bytes: SIZE.world, seeds: [5, 32] },
    { kind: 2, slot: 0, name: "event log", bytes: SIZE.evlog, seeds: [2, 32] },
    ...Array.from({ length: N }, (_, j) => ({ kind: 3, slot: j, name: `input ${j}`, bytes: SIZE.input, seeds: [2, 32, 1] })),
    ...Array.from({ length: MARKETS }, (_, k) => ({ kind: 4, slot: k, name: `market ${k}`, bytes: SIZE.market, seeds: [6, 1, 1] })),
    { kind: 5, slot: 0, name: "drop queue", bytes: SIZE.drops, seeds: [5, 32] },
  ];
}

/** The 5 sealed map blobs (checked against maps/map_blob_hashes_v1.txt). */
export function mapBlobs(root = ROOT): { stem: string; blob: Buffer; hash: string }[] {
  const hashes = Object.fromEntries(readFileSync(join(root, "maps/map_blob_hashes_v1.txt"), "utf8").split("\n").filter((l) => l.trim() && !l.startsWith("#")).map((l) => { const [h, f] = l.trim().split(/\s+/); return [f.replace(/^.*\//, "").replace(".mapblob", ""), h]; }));
  return MAP_STEMS.map((stem) => {
    const blob = readFileSync(join(root, `maps/${stem}.mapblob`));
    const hash = hashes[stem];
    if (createHash("sha256").update(blob).digest("hex") !== hash) throw new Error(`${stem}: blob hash differs from map_blob_hashes_v1.txt`);
    return { stem, blob, hash };
  });
}
export const mapSpace = (blobLen: number) => MAP_HDR + blobLen;

// ------------------------------------------------------------------ the plan
export type Role = "deployer" | "game-authority" | "decide-payer" | "crank-payer" | "house-claim" | "program-id" | "buffer" | "map-key";
/** what happens to lamports a step moves out of the payer */
export type Fate = "locked" | "refundable" | "transient" | "spent";
/** `count` accounts of `bytes` each; `lamports` = their total */
export interface Acct { name: string; bytes: number; count?: number; lamports: number; fate: Fate; note?: string }
export interface Step {
  n: number; phase: string; chain: "solana" | "rollup"; what: string;
  /** signer roles; the first is the fee payer */
  signers: Role[]; txs: number; sigsPerTx: number; feeLamports: number;
  /** the role whose lamports fund `creates` / `moves` */
  payer: Role; creates: Acct[]; moves?: Acct[];
}
export interface PlanInput {
  soBytes: number; maxLen: number; arenas: number[]; matches: number; maps: { stem: string; bytes: number }[];
  rent: (bytes: number) => number; sigFee?: number; writeChunk?: number;
  treasuryLamports?: number; dropqTopupLamports?: number; crownRentLamports?: number; undelegationFeeLamports?: number;
  /** extra lamports a role keeps above its peak (bridge rule: the decide payer never goes below 0.5 SOL for a top-up) */
  keep?: Partial<Record<Role, number>>;
}
export const DEFAULTS = {
  /** devnet base fee (getFeeForMessage, 1 signature) */
  sigFee: 5_000,
  /** solana-cli 3.x program write: ≈ 1,232 B packet − signature, keys, blockhash, Write header, compute-budget ix */
  writeChunk: 960,
  /** the Crown Core-asset rent paid by the treasury per settled match (tools/keeper/policy.ts ASSET_RENT_LAMPORTS) */
  crownRentLamports: 4_200_000,
  /** treasury funding for the run: 20 Crowns + margin (bridge treasuryMin 0.01 SOL) */
  treasuryLamports: 100_000_000,
  /** bridge dropqTopup: 12 matches × 6 econ commits × 1,000,000 (fee-vault commits from the 26th) */
  dropqTopupLamports: 12 * ECON_ACCOUNTS * COMMIT_FEE_LAMPORTS,
  /** MagicBlock at undelegation of a Match: 3,000,000 per session + 1,000,000 per commit after the first (≤ 4 round
   * commits + the finalize commit; policy.ts note). Budgeted as an upper bound [CHECK on the first devnet match]. */
  undelegationFeeLamports: 3_000_000 + 4 * 1_000_000,
} as const;

export function buildPlan(p: PlanInput): Step[] {
  const sigFee = p.sigFee ?? DEFAULTS.sigFee, chunk = p.writeChunk ?? DEFAULTS.writeChunk;
  const R = p.rent;
  const steps: Step[] = [];
  const add = (s: Omit<Step, "n" | "feeLamports"> & { feeLamports?: number }) => steps.push({ ...s, n: steps.length + 1, feeLamports: s.feeLamports ?? (s.chain === "rollup" ? 0 : s.txs * s.sigsPerTx * sigFee) });
  const pd = SIZE.programDataHdr + p.maxLen;
  const writes = Math.ceil(p.soBytes / chunk);
  // 1. deploy (solana program deploy --max-len): the CLI funds the buffer with the PROGRAM DATA rent at max-len, writes,
  // then DeployWithMaxDataLen drains the buffer to the payer before paying the program data (one rent at a time)
  add({ phase: "deploy", chain: "solana", what: "create buffer (rent = program data at max-len)", signers: ["deployer", "buffer"], txs: 1, sigsPerTx: 2, payer: "deployer",
    creates: [{ name: "buffer", bytes: SIZE.bufferHdr + p.soBytes, lamports: R(pd), fate: "transient", note: "drained back to the deployer by the deploy instruction" }] });
  add({ phase: "deploy", chain: "solana", what: `write .so (${p.soBytes.toLocaleString("en-US")} B in ≈ ${chunk} B chunks)`, signers: ["deployer"], txs: writes, sigsPerTx: 1, payer: "deployer", creates: [] });
  add({ phase: "deploy", chain: "solana", what: `deploy with max-len ${p.maxLen.toLocaleString("en-US")} (program + program data)`, signers: ["deployer", "program-id"], txs: 1, sigsPerTx: 2, payer: "deployer",
    creates: [
      { name: "program", bytes: SIZE.program, lamports: R(SIZE.program), fate: "locked" },
      { name: "program data", bytes: pd, lamports: R(pd), fate: "refundable", note: "`solana program close` (ends the program for good)" },
    ],
    moves: [{ name: "buffer drained", bytes: 0, lamports: -R(pd), fate: "transient" }] });
  // 2. config (admin = the upgrade authority signs; game authority = the bridge's authority)
  add({ phase: "config", chain: "solana", what: "initialize_config (admin = upgrade authority)", signers: ["deployer"], txs: 1, sigsPerTx: 1, payer: "deployer",
    creates: [{ name: "config", bytes: SIZE.config, lamports: R(SIZE.config), fate: "locked" }] });
  // 3. maps (shared by every pool arena)
  for (const m of p.maps) {
    const sp = mapSpace(m.bytes);
    add({ phase: "maps", chain: "solana", what: `create map ${m.stem}`, signers: ["game-authority", "map-key"], txs: 1, sigsPerTx: 2, payer: "game-authority",
      creates: [{ name: `map ${m.stem}`, bytes: sp, lamports: R(sp), fate: "locked" }] });
    add({ phase: "maps", chain: "solana", what: `upload_map_chunk ${m.stem} (${MAP_CHUNK} B each)`, signers: ["game-authority"], txs: Math.ceil(m.bytes / MAP_CHUNK), sigsPerTx: 1, payer: "game-authority", creates: [] });
    add({ phase: "maps", chain: "solana", what: `seal_map ${m.stem}`, signers: ["game-authority"], txs: 1, sigsPerTx: 1, payer: "game-authority", creates: [] });
  }
  // 4. arenas
  for (const id of p.arenas) {
    const ph = `arena ${id}`;
    add({ phase: ph, chain: "solana", what: "init_arena (arena, world, event log)", signers: ["game-authority"], txs: 1, sigsPerTx: 1, payer: "game-authority",
      creates: [["arena", SIZE.arena], ["world", SIZE.world], ["event log", SIZE.evlog]].map(([name, bytes]) => ({ name: name as string, bytes: bytes as number, lamports: R(bytes as number), fate: "locked" as Fate })) });
    add({ phase: ph, chain: "solana", what: `init_input × ${N} (${INPUT_PER_TX} per tx)`, signers: ["game-authority"], txs: Math.ceil(N / INPUT_PER_TX), sigsPerTx: 1, payer: "game-authority",
      creates: [{ name: "InputBuf", bytes: SIZE.input, count: N, lamports: N * R(SIZE.input), fate: "locked" }] });
    add({ phase: ph, chain: "solana", what: "set_arena (maps, parts, slot_ms)", signers: ["game-authority"], txs: 1, sigsPerTx: 1, payer: "game-authority", creates: [] });
    add({ phase: ph, chain: "solana", what: `init_econ × ${MARKETS + 1} (${MARKETS} Markets + DropQueue)`, signers: ["game-authority"], txs: MARKETS + 1, sigsPerTx: 1, payer: "game-authority",
      creates: [{ name: "Market", bytes: SIZE.market, count: MARKETS, lamports: MARKETS * R(SIZE.market), fate: "locked" }, { name: "DropQueue", bytes: SIZE.drops, lamports: R(SIZE.drops), fate: "locked" }] });
    const del = delegations();
    const big = Math.max(...del.map((d) => d.bytes));
    add({ phase: ph, chain: "solana", what: `delegate_sim × ${del.length} to the rollup validator (1 per tx)`, signers: ["game-authority"], txs: del.length, sigsPerTx: 1, payer: "game-authority",
      creates: [
        { name: "delegation record", bytes: SIZE.delegationRecord, count: del.length, lamports: del.length * R(SIZE.delegationRecord), fate: "locked", note: "returned on undelegation (none planned)" },
        ...[...new Set(del.map((d) => metadataSize(d.seeds)))].map((b) => { const c = del.filter((d) => metadataSize(d.seeds) === b).length; return { name: "delegation metadata", bytes: b, count: c, lamports: c * R(b), fate: "locked" as Fate, note: "returned on undelegation (none planned)" }; }),
      ],
      // the delegation buffer of each account is created and closed inside its own tx: the peak is the largest one
      moves: [{ name: `delegation buffer (largest: ${big} B, opened and closed in its tx)`, bytes: big, lamports: 0, fate: "transient" }] });
    add({ phase: ph, chain: "rollup", what: "set_input_lead 13", signers: ["game-authority"], txs: 1, sigsPerTx: 1, payer: "game-authority", creates: [], feeLamports: 0 });
  }
  // 5. treasury (pays each Crown's Core asset rent at the finalize)
  add({ phase: "treasury", chain: "solana", what: "fund the treasury PDA (Crown asset rent)", signers: ["game-authority"], txs: 1, sigsPerTx: 1, payer: "game-authority", creates: [],
    moves: [{ name: "treasury", bytes: 0, lamports: p.treasuryLamports ?? DEFAULTS.treasuryLamports, fate: "spent", note: `≈ ${(DEFAULTS.crownRentLamports / 1e9).toFixed(4)} SOL per Crown into its Core asset; the rest stays in the PDA` }] });
  // 6. the bridge, per match (Solana side; the ≈ 11.9k rollup transactions of a match are free)
  if (p.matches > 0) {
    const M = p.matches;
    add({ phase: "matches (bridge)", chain: "solana", what: `create_match × ${M} (fee: decide payer)`, signers: ["decide-payer", "game-authority"], txs: M, sigsPerTx: 2, payer: "game-authority",
      creates: [{ name: "Match", bytes: SIZE.match, count: M, lamports: M * R(SIZE.match), fate: "locked", note: "never closed (the vault record, vault.rs)" }] });
    const md = metadataSize([5, 16]);
    add({ phase: "matches (bridge)", chain: "solana", what: `delegate_match × ${M}`, signers: ["decide-payer", "game-authority"], txs: M, sigsPerTx: 2, payer: "game-authority",
      creates: [
        { name: "Match delegation record", bytes: SIZE.delegationRecord, count: M, lamports: M * R(SIZE.delegationRecord), fate: "refundable", note: "returned at the finalize's undelegation" },
        { name: "Match delegation metadata", bytes: md, count: M, lamports: M * R(md), fate: "refundable", note: "returned at the finalize's undelegation" },
      ] });
    add({ phase: "matches (bridge)", chain: "solana", what: `dropq_topup × ${p.arenas.length} (first match of each arena; 12 matches of fee-vault commits)`, signers: ["decide-payer"], txs: p.arenas.length, sigsPerTx: 1, payer: "decide-payer", creates: [],
      moves: p.arenas.map((id) => ({ name: `drop queue ${id} top-up`, bytes: 0, lamports: p.dropqTopupLamports ?? DEFAULTS.dropqTopupLamports, fate: "spent" as Fate, note: "fee-vault commits, 6 × 0.001 SOL per match from the 26th commit" })) });
    add({ phase: "matches (bridge)", chain: "rollup", what: `undelegation of each Match at finalize (MagicBlock fee, upper bound) × ${M}`, signers: ["decide-payer"], txs: M, sigsPerTx: 1, payer: "game-authority", creates: [], feeLamports: 0,
      moves: [{ name: "undelegation fees", bytes: 0, lamports: M * (p.undelegationFeeLamports ?? DEFAULTS.undelegationFeeLamports), fate: "spent", note: "[CHECK] who is debited, on the first devnet match" }] });
    add({ phase: "matches (bridge)", chain: "solana", what: "claim_crown × 1 (FIN-01: the house claim-only wallet, fee only)", signers: ["house-claim"], txs: 1, sigsPerTx: 1, payer: "house-claim", creates: [] });
  }
  return steps;
}

// ------------------------------------------------------------------ totals
export interface Totals {
  byRole: Record<string, { peak: number; end: number; fees: number }>;
  locked: number; refundable: number; spent: number; fees: number; transientPeak: number;
  /** what every role together must hold at the start (Σ role peaks) and what the run costs for good */
  peakAll: number; costAll: number; txs: number; solanaTxs: number;
}
export function totals(steps: Step[]): Totals {
  const byRole: Totals["byRole"] = {};
  const r = (k: string) => (byRole[k] ??= { peak: 0, end: 0, fees: 0 });
  let locked = 0, refundable = 0, spent = 0, fees = 0, transientPeak = 0, txs = 0, solanaTxs = 0;
  for (const s of steps) {
    txs += s.txs; if (s.chain === "solana") solanaTxs += s.txs;
    const fp = r(s.signers[0]);
    fp.fees += s.feeLamports; fees += s.feeLamports;
    fp.end += s.feeLamports; fp.peak = Math.max(fp.peak, fp.end);
    const py = r(s.payer);
    // credits first: the deploy instruction drains the buffer to the payer before it pays the program data
    for (const a of s.moves ?? []) if (a.lamports < 0) py.end += a.lamports;
    for (const a of s.creates) {
      py.end += a.lamports;
      if (a.fate === "locked") locked += a.lamports; else if (a.fate === "refundable") refundable += a.lamports; else if (a.fate === "spent") spent += a.lamports;
      py.peak = Math.max(py.peak, py.end);
    }
    for (const a of s.moves ?? []) {
      if (a.lamports <= 0) continue; // credits done above; 0 = opened and closed in one tx (withDelegationBuffers)
      py.end += a.lamports;
      if (a.fate === "spent") spent += a.lamports;
      py.peak = Math.max(py.peak, py.end);
    }
    for (const a of s.creates) if (a.fate === "transient") transientPeak = Math.max(transientPeak, a.lamports);
  }
  // the deploy buffer (step 1) is drained in the deploy step: neither locked nor spent
  const peakAll = Object.values(byRole).reduce((a, v) => a + v.peak, 0);
  const costAll = Object.values(byRole).reduce((a, v) => a + v.end, 0);
  return { byRole, locked, refundable, spent, fees, transientPeak, peakAll, costAll, txs, solanaTxs };
}

/** Delegation buffers are opened and closed in one tx: the payer must hold rent(largest delegated account) above its
 * running balance at that moment. Added to the game authority's final peak here (conservative; ≈ 0.05 SOL). */
export function withDelegationBuffers(t: Totals, steps: Step[], rent: (b: number) => number): Totals {
  const big = Math.max(0, ...steps.flatMap((s) => (s.moves ?? []).filter((m) => m.fate === "transient" && m.bytes > 0).map((m) => m.bytes)));
  if (big && t.byRole["game-authority"]) t.byRole["game-authority"].peak += rent(big);
  t.peakAll = Object.values(t.byRole).reduce((a, v) => a + v.peak, 0);
  return t;
}

/** Per role: need = peak + keep. The --execute gate: every listed balance must reach its role's need. */
export function needs(t: Totals, keep: Partial<Record<Role, number>> = {}): Record<string, number> {
  const roles = [...new Set([...Object.keys(t.byRole), ...Object.keys(keep)])].filter((k) => !["program-id", "buffer", "map-key"].includes(k));
  return Object.fromEntries(roles.map((k) => [k, (t.byRole[k]?.peak ?? 0) + (keep[k as Role] ?? 0)]));
}
export function check(need: Record<string, number>, balances: Record<string, number>): { ok: boolean; short: { role: string; have: number; need: number }[] } {
  const short = Object.entries(balances).filter(([k, have]) => need[k] != null && have < need[k]).map(([role, have]) => ({ role, have, need: need[role] }));
  return { ok: short.length === 0, short };
}
/** Kept above the peak: the decide payer 0.5 SOL (markets.ts dropqTopup walletKeep: below it the bridge skips the
 * DropQueue top-up); the crank payer 0.1 SOL (rollup fees are 0; a funded payer account, [CHECK] devnet-as escrow
 * rules); the house claim wallet 0.01 SOL (claim_crown fee + the Core transfer it pays); the deployer and the game
 * authority 0.2 SOL each (re-sent writes / set-up txs, more matches than budgeted). */
export const KEEP: Partial<Record<Role, number>> = { deployer: 200_000_000, "game-authority": 200_000_000, "decide-payer": 500_000_000, "crank-payer": 100_000_000, "house-claim": 10_000_000 };
/** The decide payer's keep may never be lowered below 0.3 SOL: during matches the bridge's DropQueue top-up
 * (markets.ts dropqTopup) pays rent + fees out of this wallet and needs headroom above its own skip threshold, so a
 * thinner wallet stalls decisions mid-match. */
export const KEEP_FLOOR: Partial<Record<Role, number>> = { "decide-payer": 300_000_000 };
export const KEEP_ROLES = Object.keys(KEEP) as Role[];
export type KeepOverride = { role: Role; lamports: number; was: number };
/** "deployer=0.005,game-authority=0.01" (SOL) → the lowered keeps. Throws on anything but a lowering of a known role's
 * keep, to a value ≥ its floor (0 for every role, 0.3 SOL for the decide payer). */
export function parseKeep(spec: string | undefined, base: Partial<Record<Role, number>> = KEEP): KeepOverride[] {
  const out: KeepOverride[] = [];
  for (const kv of (spec ?? "").split(",").map((x) => x.trim()).filter(Boolean)) {
    const m = /^([a-z-]+)=(.*)$/.exec(kv);
    if (!m) throw new Error(`keep override '${kv}': expected role=SOL`);
    const role = m[1] as Role;
    if (!KEEP_ROLES.includes(role)) throw new Error(`keep override: unknown role '${m[1]}' (${KEEP_ROLES.join(", ")})`);
    if (!/^\d+(\.\d{1,9})?$/.test(m[2])) throw new Error(`keep override ${role}: '${m[2]}' is not a SOL amount (>= 0, at most 9 decimals)`);
    if (out.some((o) => o.role === role)) throw new Error(`keep override ${role}: given twice`);
    const lamports = Math.round(Number(m[2]) * 1e9), was = base[role] ?? 0, floor = KEEP_FLOOR[role] ?? 0;
    if (lamports > was) throw new Error(`keep override ${role}=${m[2]}: an override may only lower the keep (default ${sol(was)} SOL)`);
    if (lamports < floor) throw new Error(`keep override ${role}=${m[2]}: below the ${sol(floor)} SOL floor (the bridge's top-up rule needs headroom during matches)`);
    out.push({ role, lamports, was });
  }
  return out;
}
export function applyKeep(base: Partial<Record<Role, number>>, o: KeepOverride[]): Partial<Record<Role, number>> {
  return { ...base, ...Object.fromEntries(o.map((x) => [x.role, x.lamports])) };
}

// ------------------------------------------------------------------ text
const sol = (l: number) => (l / 1e9).toFixed(6);
export function render(steps: Step[], t: Totals, p: { soBytes: number; maxLen: number; arenas: number[]; matches: number; rentSource: string }): string {
  const o: string[] = [];
  o.push(`# A6 devnet plan (dry run): fall_rush_arena .so ${p.soBytes.toLocaleString("en-US")} B, --max-len ${p.maxLen.toLocaleString("en-US")}, arenas ${p.arenas.join(",")}, ${p.matches} matches budgeted; rent: ${p.rentSource}`);
  o.push("# Nothing below is sent by --dry-run. Signers are roles, never keys. SOL amounts are devnet SOL.");
  let ph = "";
  for (const s of steps) {
    if (s.phase !== ph) { ph = s.phase; o.push(`\n## ${ph}`); }
    o.push(`${String(s.n).padStart(2)}. [${s.chain}] ${s.what}  | tx ${s.txs} | signers ${s.signers.join(" + ")} (fee payer ${s.signers[0]}) | fee ${sol(s.feeLamports)}`);
    for (const a of s.creates) o.push(`      + ${a.name}${a.count ? ` × ${a.count}` : ""}: ${a.bytes} B${a.count ? " each" : ""}, rent ${sol(a.lamports)} (${a.fate}${a.note ? `; ${a.note}` : ""}) paid by ${s.payer}`);
    for (const a of s.moves ?? []) o.push(`      ~ ${a.name}: ${a.lamports ? sol(a.lamports) : `${a.bytes} B`} (${a.fate}${a.note ? `; ${a.note}` : ""})`);
  }
  o.push("\n## totals");
  o.push(`transactions: ${t.txs} (${t.solanaTxs} on Solana devnet)`);
  o.push(`fees: ${sol(t.fees)} SOL`);
  o.push(`locked (rent kept in accounts): ${sol(t.locked)} SOL`);
  o.push(`refundable (program data via program close; match delegation records at undelegation): ${sol(t.refundable)} SOL`);
  o.push(`spent (treasury, top-ups, undelegation fees): ${sol(t.spent)} SOL`);
  o.push(`transient (deploy buffer, refunded inside the deploy): ${sol(t.transientPeak)} SOL`);
  o.push("per role (peak = the most the role is down at any moment; end = down after the run):");
  for (const [k, v] of Object.entries(t.byRole)) if (v.peak || v.end) o.push(`  ${k.padEnd(15)} peak ${sol(v.peak)}  end ${sol(v.end)}  fees ${sol(v.fees)}`);
  o.push(`peak, all roles together: ${sol(t.peakAll)} SOL; cost after the run: ${sol(t.costAll)} SOL (of which refundable ${sol(t.refundable)})`);
  return o.join("\n");
}

// ------------------------------------------------------------------ the .so check (--execute)
export const ARENA_ID_B58 = "7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4";
export const LIVE_ID_B58 = "4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4";
/** Anchor's per-instruction log strings that only the `--features arena` build has (checked on the d02e9df builds:
 * present in fall_rush_arena.so, absent in fall_rush.so) */
export const ARENA_ONLY_IX = ["Instruction: AdvanceBeat", "Instruction: CommitIntent", "Instruction: ClaimCrown"];
/** Problems with a .so meant for the Arena program (empty = OK): its declare_id bytes must be the Arena id, never the
 * live id, and the arena-only instructions must be compiled in. */
export function soProblems(so: Buffer): string[] {
  const p: string[] = [];
  if (so.indexOf(new PublicKey(ARENA_ID_B58).toBuffer()) < 0) p.push(`the .so does not contain the program id ${ARENA_ID_B58}`);
  if (so.indexOf(new PublicKey(LIVE_ID_B58).toBuffer()) >= 0) p.push("the .so contains the live program id (a build without --features arena)");
  for (const s of ARENA_ONLY_IX) if (so.indexOf(Buffer.from(s)) < 0) p.push(`the .so has no "${s}" (not built with --features arena)`);
  return p;
}

// ------------------------------------------------------------------ CLI
async function rpcRent(url: string, sizes: number[]): Promise<Map<number, number>> {
  const m = new Map<number, number>();
  let id = 0;
  for (const s of [...new Set(sizes)].sort((a, b) => a - b)) {
    for (let i = 0; ; i++) {
      const r = await fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id: ++id, method: "getMinimumBalanceForRentExemption", params: [s] }) });
      const j: any = await r.json().catch(() => ({}));
      if (typeof j.result === "number") { m.set(s, j.result); break; }
      if (i >= 5) throw new Error(`getMinimumBalanceForRentExemption(${s}): ${JSON.stringify(j.error ?? j)}`);
      await new Promise((ok) => setTimeout(ok, 1_000 * (i + 1))); // public RPC: 429s are normal
    }
    await new Promise((ok) => setTimeout(ok, 150));
  }
  return m;
}
/** every account size a plan asks rent for (to fetch them in one pass) */
function sizesOf(p: Omit<PlanInput, "rent">): number[] {
  const probe: number[] = [];
  buildPlan({ ...p, rent: (b) => { probe.push(b); return 0; } });
  return probe;
}

if (import.meta.main) {
  const a = process.argv.slice(2);
  if (a[0] === "--so-check") {
    const p = soProblems(readFileSync(a[1]));
    for (const x of p) console.error(x);
    process.exit(p.length ? 3 : 0);
  }
  const arg = (k: string, d?: string) => { const i = a.indexOf(k); return i >= 0 ? a[i + 1] : d; };
  const so = arg("--so");
  const soBytes = so ? statSync(so).size : Number(arg("--so-bytes", "1405008"));
  const maxLen = Number(arg("--max-len", "1500000"));
  if (!(soBytes > 0) || !(maxLen >= soBytes)) { console.error(`bad sizes: .so ${soBytes} B, max-len ${maxLen}`); process.exit(2); }
  const arenas = arg("--arenas", "1,2")!.split(",").map(Number);
  const matches = Number(arg("--matches", "10"));
  const maps = mapBlobs().map((m) => ({ stem: m.stem, bytes: m.blob.length }));
  const base = { soBytes, maxLen, arenas, matches, maps };
  const mode = arg("--rent", "offline")!;
  let rent: (b: number) => number = rentExempt, rentSource = "offline formula (len + 128) × 3,480 × 2";
  if (mode === "rpc") {
    const url = arg("--rpc", "https://api.devnet.solana.com")!;
    const table = await rpcRent(url, sizesOf(base));
    rent = (b) => { const v = table.get(b); if (v == null) throw new Error(`no rent for ${b}`); return v; };
    rentSource = `getMinimumBalanceForRentExemption (${new URL(url).host}, ${table.size} sizes)`;
    const save = arg("--save-rent");
    if (save) writeFileSync(save, JSON.stringify({ source: `getMinimumBalanceForRentExemption ${new URL(url).host}`, at: new Date().toISOString(), rent: Object.fromEntries(table) }, null, 1) + "\n");
    const off = [...table].filter(([s, v]) => v !== rentExempt(s));
    if (off.length) rentSource += `; differs from the formula at ${off.length} sizes`;
  } else if (mode.startsWith("file:")) {
    // a recorded table {"<bytes>": lamports} (docs/proof/a6/rent-devnet.json, from `--rent rpc --save-rent <file>`)
    const f = mode.slice(5), table = JSON.parse(readFileSync(f, "utf8")).rent as Record<string, number>;
    rent = (b) => { const v = table[String(b)]; if (v == null) throw new Error(`${f}: no rent for ${b} B`); return v; };
    rentSource = `recorded getMinimumBalanceForRentExemption table (${f.replace(/^.*\//, "")})`;
  } else if (mode !== "offline") { console.error("--rent offline|rpc|file:<path>"); process.exit(2); }
  const steps = buildPlan({ ...base, rent });
  const t = withDelegationBuffers(totals(steps), steps, rent);
  let ko: KeepOverride[];
  try { ko = parseKeep(arg("--keep")); } catch (e) { console.error(`REFUSED: ${(e as Error).message}`); process.exit(3); }
  const need = needs(t, applyKeep(KEEP, ko));
  const chk = arg("--check");
  if (a.includes("--budget")) { console.log(Object.values(need).reduce((x, v) => x + v, 0)); process.exit(0); }
  if (chk) {
    const bal = Object.fromEntries(chk.split(",").map((kv) => { const [k, v] = kv.split("="); return [k, Number(v)]; }));
    for (const [k, v] of Object.entries(bal)) if (!Number.isFinite(v)) { console.error(`--check: ${k} has no balance`); process.exit(2); }
    const c = check(need, bal);
    for (const s of c.short) console.error(`STOP: ${s.role} holds ${sol(s.have)} SOL, needs ${sol(s.need)} SOL (peak + keep)`);
    if (!c.ok) process.exit(4);
    console.log(`balances OK: ${Object.keys(bal).map((k) => `${k} ${sol(bal[k])} ≥ ${sol(need[k])}`).join("; ")}`);
    process.exit(0);
  }
  if (a.includes("--json")) console.log(JSON.stringify({ input: { ...base, rentSource }, steps, totals: t, needs: need, keepOverrides: ko }, null, 1));
  else {
    console.log(render(steps, t, { soBytes, maxLen, arenas, matches, rentSource }));
    console.log("need per role (peak + keep; fund at least this before --execute):");
    for (const [k, v] of Object.entries(need)) console.log(`  ${k.padEnd(15)} ${sol(v)} SOL`);
    if (ko.length) console.log(`keep overrides (lowered from the default keep): ${ko.map((x) => `${x.role} ${sol(x.lamports)} SOL (default ${sol(x.was)})`).join("; ")}`);
    console.log(`budget (Σ needs; the approval file's budget_sol must be ≥ this): ${sol(Object.values(need).reduce((a, v) => a + v, 0))} SOL`);
  }
  if (so && existsSync(so)) console.log(`# .so sha256 ${createHash("sha256").update(readFileSync(so)).digest("hex")}`);
}
