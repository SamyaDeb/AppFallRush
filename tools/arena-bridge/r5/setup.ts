// R5 set-up on the local MagicBlock stack (idempotent; as tools/keeper/setup.ts + econ.ts setupEcon, raw instructions):
//   config → the 5 sealed map blobs (shared by every pool arena) → per arena: init_arena, 12 InputBufs (the Arena
//   build's init_input), set_arena (maps, PARTS, slot_ms 50), delegation (arena, world, event log, inputs), the econ
//   accounts (DropQueue + 5 Markets, created + delegated), set_input_lead LEAD (13) on the rollup → the treasury →
//   the drop buyer's ChipBalance (init + delegate + faucet) → SOL for the bridge's payers.
// Env: R5_STATE (keys dir parent, outside the repo), R5_ARENAS (5,6), R5_PARTS (1), R5_LEAD (13), R5_PAYERS (pubkeys to
// fund, comma list). Prints a JSON summary (public keys and signatures only).
// A6 devnet (scripts/a6-devnet.sh --execute only): R5_NET=devnet → no airdrop of any kind (the harness buyer, the
// payers), R5_ADMIN (the upgrade authority: signs initialize_config), R5_AUTHORITY (the game authority), R5_SLOT_MS
// (measured), R5_TREASURY_LAMPORTS, R5_VALIDATOR, R5_BASE_RPC / R5_ER_RPC. The account list and its order come from
// plan.ts (the dry run prints the same list).
import { Keypair, PublicKey, SystemProgram } from "@solana/web3.js";
import { EPHEMERAL_SPL_TOKEN } from "../src/markets.ts";
import { RENT_POOL, RENT_POOL_FUND, RENT_POOL_MIN, topupPrereqFailures } from "./prereqs.ts";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { E, I, MAP_STEMS, MARKETS, N, P, X, airdrop, base, configHash, er, info, loadKp, must, send, waitFor } from "./lib.ts";
import { INPUT_PER_TX, MAP_CHUNK, delegations, mapBlobs, mapSpace } from "./plan.ts";
import { DELEGATION_PROGRAM } from "../src/ix.ts";

const STATE = process.env.R5_STATE ?? join(homedir(), ".local/state/fall-rush/arena-r5");
const KEYS = join(STATE, "keys");
mkdirSync(KEYS, { recursive: true, mode: 0o700 });
const ARENAS = (process.env.R5_ARENAS ?? "5,6").split(",").map(Number);
const PARTS = Number(process.env.R5_PARTS ?? 1);
const LEAD = Number(process.env.R5_LEAD ?? 13);
const NET = process.env.R5_NET ?? "local";
if (NET !== "local" && NET !== "devnet") throw new Error("R5_NET: local | devnet");
const DEVNET = NET === "devnet";
const SLOT_MS = Number(process.env.R5_SLOT_MS ?? 50);
const TREASURY = Number(process.env.R5_TREASURY_LAMPORTS ?? 2_000_000_000);
if (DEVNET && (!process.env.R5_ADMIN || !process.env.R5_AUTHORITY || !process.env.R5_VALIDATOR || !process.env.R5_BASE_RPC || !process.env.R5_ER_RPC || !process.env.R5_SLOT_MS || !process.env.R5_TREASURY_LAMPORTS)) throw new Error("R5_NET=devnet needs R5_ADMIN, R5_AUTHORITY, R5_VALIDATOR, R5_BASE_RPC, R5_ER_RPC, R5_SLOT_MS, R5_TREASURY_LAMPORTS");
if (!(SLOT_MS >= 1 && SLOT_MS <= 255)) throw new Error("R5_SLOT_MS: 1..255");
const wallet = loadKp(process.env.R5_AUTHORITY ?? join(homedir(), ".config/solana/id.json"));
const auth = wallet.publicKey;
/** the config admin = the program's upgrade authority (local: the same wallet) */
const admin = process.env.R5_ADMIN ? loadKp(process.env.R5_ADMIN) : wallet;
const out: any = { authority: auth.toBase58(), arenas: {}, sigs: {} };
const t0 = Date.now();

/** A keypair in the state dir (0600), created when missing; secret keys are never printed. */
export function stateKey(name: string): Keypair {
  const p = join(KEYS, `${name}.json`);
  if (existsSync(p)) return loadKp(p);
  const k = Keypair.generate();
  writeFileSync(p, JSON.stringify(Array.from(k.secretKey)), { mode: 0o600 });
  return k;
}

// 1. config
if (!(await info(base, P.config()))) {
  out.sigs.config = await must(base, [I.initializeConfig(admin.publicKey, auth, configHash("ruleset_v1.json"), configHash("map_pool_v1.json"))], [admin], "initialize_config");
}
// 2. maps (sealed against maps/map_blob_hashes_v1.txt)
const maps: PublicKey[] = [];
for (const { stem, blob, hash: want } of mapBlobs()) {
  const kp = stateKey(`map-${stem}`);
  maps.push(kp.publicKey);
  let a = await info(base, kp.publicKey);
  if (a && a.data[44] === 1) continue;
  if (!a) {
    const space = mapSpace(blob.length);
    const lamports = await base.t("getMinimumBalanceForRentExemption", [space]);
    await must(base, [SystemProgram.createAccount({ fromPubkey: auth, newAccountPubkey: kp.publicKey, lamports, space, programId: P.program })], [wallet, kp], `create map ${stem}`);
    a = await waitFor(() => info(base, kp.publicKey), 30_000);
  }
  const mapId = stem === "Lobby" ? 254 : MAP_STEMS.indexOf(stem);
  const CH = MAP_CHUNK;
  for (let o = 0; o < blob.length; o += CH) {
    const have = a!.data.subarray(80 + o, 80 + Math.min(blob.length, o + CH));
    if (a!.data[0] !== 0 && have.equals(blob.subarray(o, o + CH))) continue;
    await must(base, [I.uploadMapChunk(auth, kp.publicKey, mapId, o, blob.length, Buffer.from(blob.subarray(o, o + CH)))], [wallet], `${stem} chunk ${o}`);
  }
  out.sigs[`seal_${stem}`] = await must(base, [I.sealMap(auth, kp.publicKey, Buffer.from(want, "hex"))], [wallet], `seal ${stem}`);
}
out.maps = maps.map((m) => m.toBase58());
// 3. arenas
for (const id of ARENAS) {
  const arena = P.arena(id);
  const s: any = (out.arenas[id] = { arena: arena.toBase58() });
  if (!(await info(base, arena))) s.init = await must(base, [I.initArena(auth, id, PARTS)], [wallet], `init_arena ${id}`);
  for (let k = 0; k < N; k += INPUT_PER_TX) {
    const todo = [];
    for (let j = k; j < k + INPUT_PER_TX; j++) if (!(await info(base, P.input(arena, j)))) todo.push(I.initInput(auth, id, j));
    if (todo.length) await must(base, todo, [wallet], `init_input ${id}/${k}`);
  }
  const ai = await info(base, arena);
  if (ai && ai.owner === P.program.toBase58()) s.setArena = await must(base, [I.setArena(auth, id, maps, PARTS, SLOT_MS)], [wallet], `set_arena ${id}`);
  // econ (W3c review M2: the gated start needs them; v1.2-P: the DropQueue for advance_beat / crank, markets for bets)
  for (let k = 0; k <= MARKETS; k++) {
    const acc = k < MARKETS ? X.market(id, k) : P.drops(arena);
    if (!(await info(base, acc))) await must(base, [E.initEcon(auth, id, k)], [wallet], `init_econ ${id}/${k}`);
  }
  // plan.ts order: arena, world, event log, 12 inputs, 5 markets, the DropQueue
  const pdaOf = (kind: number, slot: number) => [arena, P.world(arena), P.evlog(arena), P.input(arena, slot), X.market(id, slot), P.drops(arena)][kind];
  const del: [number, number, PublicKey][] = delegations().map((d) => [d.kind, d.slot, pdaOf(d.kind, d.slot)]);
  let n = 0;
  for (const [kind, slot, k] of del) {
    const a = await waitFor(() => info(base, k), 30_000);
    if (!a) throw new Error(`account ${k.toBase58()} missing before delegation`);
    if (a.owner === DELEGATION_PROGRAM.toBase58()) continue;
    await must(base, [I.delegateSim(auth, kind, id, slot, k)], [wallet], `delegate ${kind}/${slot} arena ${id}`);
    n++;
  }
  s.delegated = n;
  if (!(await waitFor(() => info(er, arena), 60_000))) throw new Error(`arena ${id} never appeared on the rollup`);
  if (!(await waitFor(() => info(er, P.world(arena)), 60_000))) throw new Error(`world ${id} never appeared on the rollup`);
  const lead = await send(er, [I.setInputLead(auth, id, LEAD)], [wallet]);
  s.inputLead = lead.err ? `error ${JSON.stringify(lead.err)}` : LEAD;
  s.drops = P.drops(arena).toBase58();
}
// 4. treasury (Core asset rent in mint_rewards: the W3c Crown)
const tb = await base.t("getBalance", [X.treasury().toBase58(), { commitment: "confirmed" }]);
if (tb.value < TREASURY / 2) out.sigs.treasury = await must(base, [SystemProgram.transfer({ fromPubkey: auth, toPubkey: X.treasury(), lamports: TREASURY - tb.value })], [wallet], "fund treasury");
// 5. the drop buyer / bettor (harness key, holds chips only on this local stack; never on devnet: no airdrop there)
if (DEVNET) { out.ms = Date.now() - t0; writeFileSync(join(STATE, "setup.json"), JSON.stringify(out, null, 1)); console.log(JSON.stringify(out)); process.exit(0); }
const buyer = stateKey("buyer");
out.buyer = buyer.publicKey.toBase58();
await airdrop(buyer.publicKey, 5);
const chips = X.chips(buyer.publicKey);
const ci = await info(base, chips);
if (!ci) await must(base, [E.initChips(buyer.publicKey), I.delegateSim(buyer.publicKey, 6, 0, 0, chips)], [buyer], "init+delegate chips");
else if (ci.owner === P.program.toBase58()) await must(base, [I.delegateSim(buyer.publicKey, 6, 0, 0, chips)], [buyer], "delegate chips");
if (await waitFor(() => info(er, chips), 30_000)) {
  const f = await send(er, [E.faucet(buyer.publicKey)], [buyer]);
  out.faucet = f.err ? `error ${JSON.stringify(f.err)}` : "ok";
}
// 6. SOL for the bridge's payers
for (const k of (process.env.R5_PAYERS ?? "").split(",").filter(Boolean)) await airdrop(new PublicKey(k), 20);
// 7. W5 R-9: the DropQueue top-up's rent pool (the ephemeral SPL token's ["rent"] PDA, absent on a fresh chain), and a
// check of everything the top-up needs before any match starts (prereqs.ts)
const bal = async (k: PublicKey) => (await base.t("getBalance", [k.toBase58(), { commitment: "confirmed" }])).value as number;
if ((await bal(RENT_POOL)) < RENT_POOL_MIN) await airdrop(RENT_POOL, RENT_POOL_FUND / 1e9);
const spl = await info(base, EPHEMERAL_SPL_TOKEN);
const payers: Record<string, number> = {};
for (const k of (process.env.R5_PAYERS ?? "").split(",").filter(Boolean)) payers[k] = await bal(new PublicKey(k));
out.topup = { rentPool: RENT_POOL.toBase58(), rentPoolLamports: await bal(RENT_POOL), payers };
const missing = topupPrereqFailures({ rentPool: out.topup.rentPoolLamports, splProgram: spl ? { executable: !!(spl as any).executable || spl.data.length > 0 } : null, payers });
if (missing.length) { console.error(`set-up: the DropQueue top-up cannot land: ${missing.join("; ")}`); out.topup.missing = missing; writeFileSync(join(STATE, "setup.json"), JSON.stringify(out, null, 1)); console.log(JSON.stringify(out)); process.exit(1); }
// what the local base layer has (the committor / Core programs: finalize's commit and the Crown need them)
out.basePrograms = {};
for (const [n, k] of [["committor", "ComtrB2KEaWgXsW1dhr1xYL4Ht4Bjj3gXnnL6KMdABq"], ["mplCore", "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d"], ["delegation", "DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh"]]) {
  const a = await info(base, new PublicKey(k));
  out.basePrograms[n] = a ? { owner: a.owner, bytes: a.data.length } : null;
}
out.ms = Date.now() - t0;
writeFileSync(join(STATE, "setup.json"), JSON.stringify(out, null, 1));
console.log(JSON.stringify(out));
process.exit(0);
