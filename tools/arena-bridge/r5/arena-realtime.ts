// A12: bring an Arena back to realtime (human) mode after a gated (AI-agent) match, so phones can Quick Match on it.
//
// A gated match leaves the arena DONE (or ABORTED) with gate_mode 1 and agent_mask ≠ 0: the relay refuses phones
// ("This arena is running an AI-agent match…", relay.mjs gateModeOf reads offset 1432) and the program refuses a lone
// set_gate(REALTIME) while agents hold seats (gate.rs P7). open_lobby clears agent_mask (it keeps gate_mode), so the
// plan is ONE transaction:
//   [open_lobby(the arena's own match_account), set_gate(REALTIME, the same window), end_sim]
// which leaves: gate_mode 0, agent_mask 0, roster empty, status DONE (between matches: nothing to join until a host's
// open_lobby points the arena at its next Match, which is what the relay and the app wait for), the match pointer and
// the gate window unchanged. With no agents seated (gated, agent_mask 0) the plan is set_gate alone. Idempotent: an
// arena already realtime with no agents gets nothing. RUNNING or a LOBBY being set up is refused (its owner decides).
// Tested: crates/rush-core-sbf-check/tests/gated.rs `a12_arena_back_to_realtime_after_a_gated_match` (the real .so,
// LiteSVM) and test/arena-realtime.test.ts (plan + instruction bytes).
//
//   node r5/arena-realtime.ts --arena 1 --authority <keypair.json> [--dry-run]
//     [--base-rpc URL (default $BASE_RPC_URL / $HELIUS_DEVNET_RPC / localhost:8899)] [--er-rpc URL (default
//     $ER_RPC_URL / https://devnet-as.magicblock.app)]
// The arena is read on Solana; when it is delegated the transaction goes to the rollup, else to Solana. Never prints a
// key or an RPC api-key. Refuses the live program.
import { Keypair, PublicKey, Transaction, type TransactionInstruction } from "@solana/web3.js";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { ARENA_PROGRAM_ID, DELEGATION_PROGRAM, Pdas, ProgramIx, arenaKeys } from "../src/ix.ts";
import { ARENA_STATUS, decodeArena, type ArenaView } from "../src/layout.ts";
import { Rpc, httpTransport } from "../src/rpc.ts";
import { sleep } from "../src/util.ts";

export const LIVE_PROGRAM = "4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4";
export type Step = "open_lobby" | "set_gate" | "end_sim";
export interface Plan { kind: "noop" | "refuse" | "send"; why: string; steps: Step[]; windowMs: number; match: string }

const STATUS_NAME = ["IDLE", "LOBBY", "RUNNING", "DONE", "ABORTED"];
export const statusName = (s: number) => STATUS_NAME[s] ?? `status ${s}`;
export const redact = (s: string) => s.replace(/(api-key=)[^&"'\s]+/gi, "$1REDACTED");

/** The window set_gate must get back to keep `window_slots` (set_gate: slots = ceil(ms / slot_ms)); 0 = program default. */
export const keepWindowMs = (a: Pick<ArenaView, "windowSlots" | "slotMs">) => a.windowSlots * Math.max(1, a.slotMs);

/** Pure: what brings `a` to realtime (see the header). */
export function planRealtime(a: ArenaView): Plan {
  const match = new PublicKey(a.matchAccount).toBase58();
  const base = { windowMs: keepWindowMs(a), match };
  if (a.status === ARENA_STATUS.RUNNING) return { kind: "refuse", why: "a match is RUNNING on this arena: leave it to its owner", steps: [], ...base };
  if (a.gateMode === 0 && a.agentMask === 0) return { kind: "noop", why: `already realtime, no agent seats (status ${statusName(a.status)})`, steps: [], ...base };
  if (a.status === ARENA_STATUS.LOBBY) return { kind: "refuse", why: "a gated LOBBY is being set up (agent match): leave it to its owner", steps: [], ...base };
  if (a.agentMask === 0) return { kind: "send", why: "gated, no agent seats: set_gate(REALTIME)", steps: ["set_gate"], ...base };
  return { kind: "send", why: `gated with agent seats 0x${a.agentMask.toString(16)}: open_lobby clears them, then set_gate(REALTIME), end_sim back to DONE`, steps: ["open_lobby", "set_gate", "end_sim"], ...base };
}

/** The plan's instructions (bridge builders, src/ix.ts). */
export function planIxs(plan: Plan, authority: PublicKey, id: number, a: ArenaView, program: PublicKey = ARENA_PROGRAM_ID): TransactionInstruction[] {
  const pix = new ProgramIx(new Pdas(program));
  const keys = arenaKeys(pix.p, id, a.maps.map((m) => new PublicKey(m)));
  return plan.steps.map((s) =>
    s === "open_lobby" ? pix.openLobby(authority, keys, new PublicKey(plan.match))
    : s === "set_gate" ? pix.setGate(authority, keys, 0, plan.windowMs)
    : pix.endSim(authority, keys));
}

/** Is `a` where the plan leaves it? */
export function isRealtime(a: ArenaView) { return a.gateMode === 0 && a.agentMask === 0 && a.status !== ARENA_STATUS.RUNNING; }

export function summary(a: ArenaView) {
  return {
    status: statusName(a.status), gateMode: a.gateMode, agentMask: `0x${a.agentMask.toString(16)}`, humanMask: `0x${a.humanMask.toString(16)}`,
    over: a.over, windowSlots: a.windowSlots, slotMs: a.slotMs, seated: a.owners.filter((o) => o.some((x) => x !== 0)).length,
    authority: new PublicKey(a.authority).toBase58(), match: new PublicKey(a.matchAccount).toBase58(),
  };
}

// ------------------------------------------------------------------ CLI
function arg(argv: string[], name: string) { const i = argv.indexOf(name); return i >= 0 ? argv[i + 1] : undefined; }

async function main(argv: string[]) {
  const out = (o: unknown) => console.log(redact(typeof o === "string" ? o : JSON.stringify(o)));
  const id = Number(arg(argv, "--arena"));
  const kpPath = arg(argv, "--authority");
  const dry = argv.includes("--dry-run");
  const program = new PublicKey(arg(argv, "--program") ?? ARENA_PROGRAM_ID.toBase58());
  if (program.toBase58() === LIVE_PROGRAM) throw new Error("refused: that is the live program");
  if (!Number.isInteger(id) || id < 0 || id > 255) throw new Error("--arena <id 0..255> required");
  if (!kpPath) throw new Error("--authority <keypair.json> required (its path; the key is never printed)");
  const kp = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(readFileSync(kpPath, "utf8"))));
  const baseUrl = arg(argv, "--base-rpc") ?? process.env.BASE_RPC_URL ?? process.env.HELIUS_DEVNET_RPC ?? "http://127.0.0.1:8899";
  const erUrl = arg(argv, "--er-rpc") ?? process.env.ER_RPC_URL ?? "https://devnet-as.magicblock.app";
  const base = new Rpc(httpTransport(baseUrl, 20_000), "base");
  const er = new Rpc(httpTransport(erUrl, 20_000), "er");
  const pda = new Pdas(program).arena(id);

  const b = (await base.getMultipleAccounts([pda.toBase58()], "confirmed")).value[0];
  if (!b) throw new Error(`arena ${id} (${pda.toBase58()}) does not exist on Solana`);
  const delegated = b.owner === DELEGATION_PROGRAM.toBase58();
  if (!delegated && b.owner !== program.toBase58()) throw new Error(`arena ${id}: unexpected owner ${b.owner}`);
  const rpc = delegated ? er : base;
  const commitment = delegated ? "processed" : "confirmed";
  const read = async () => { const x = (await rpc.getMultipleAccounts([pda.toBase58()], commitment)).value[0]; if (!x) throw new Error("arena not readable where it lives"); return decodeArena(x.data); };
  const before = await read();
  out({ arena: id, pda: pda.toBase58(), lives: delegated ? "rollup (delegated)" : "solana", before: summary(before) });
  if (new PublicKey(before.authority).toBase58() !== kp.publicKey.toBase58()) throw new Error(`--authority ${kp.publicKey.toBase58()} is not the arena authority`);
  const plan = planRealtime(before);
  out({ plan: plan.kind, why: plan.why, steps: plan.steps, windowMs: plan.windowMs, match: plan.match, tx: plan.steps.length ? 1 : 0 });
  if (plan.kind === "refuse") { process.exitCode = 2; return; }
  if (plan.kind === "noop" || dry) return;

  const balance = async () => (await base.t("getBalance", [kp.publicKey.toBase58(), { commitment: "confirmed" }])).value as number;
  const lam0 = await balance();
  const tx = new Transaction().add(...planIxs(plan, kp.publicKey, id, before, program));
  tx.feePayer = kp.publicKey;
  tx.recentBlockhash = (await rpc.getLatestBlockhash(commitment)).blockhash;
  tx.sign(kp);
  // sent once, preflighted (a program refusal comes back here, nothing lands); never re-sent: on a timeout the
  // arena is re-read instead
  const sig = await rpc.sendTransaction(tx.serialize(), false);
  out({ sent: sig, to: delegated ? "rollup" : "solana" });
  let st = null;
  for (let i = 0; i < 120 && !(st && (delegated || st.confirmationStatus === "confirmed" || st.confirmationStatus === "finalized")); i++) { await sleep(500); st = (await rpc.getSignatureStatuses([sig]).catch(() => [null]))[0]; }
  if (st?.err) throw new Error(`transaction failed: ${JSON.stringify(st.err)}`);
  const fee = await rpc.t("getTransaction", [sig, { encoding: "json", commitment: "confirmed", maxSupportedTransactionVersion: 0 }]).then((r: any) => r?.meta?.fee ?? null).catch(() => null);
  const after = await read();
  const lam1 = await balance();
  out({ sig, status: st ? st.confirmationStatus ?? "processed" : "unconfirmed (re-read)", fee, authoritySolanaLamports: { before: lam0, after: lam1, spent: lam0 - lam1 }, after: summary(after) });
  if (!isRealtime(after)) { process.exitCode = 1; out("NOT realtime after the transaction"); }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main(process.argv.slice(2)).catch((e) => { console.error(redact(String(e?.message ?? e))); process.exit(1); });
