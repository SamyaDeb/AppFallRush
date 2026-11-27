// Review of cp/d2-bridge (HIGH 1-2, MEDIUM 3-4, LOW 5-6). Each test failed on 5cb3f98 before its fix
// (docs/proof/a4/final-review-tests.txt).
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey, Transaction, type TransactionInstruction } from "@solana/web3.js";
import { randomBytes } from "node:crypto";
import { startEmulated, type Stack } from "../src/app.ts";
import { Emulator } from "../src/emulator/chain.ts";
import { ARENA_PROGRAM_ID, ProgramIx, arenaKeys, cuLimit } from "../src/ix.ts";
import { ARENA, MATCH, N, RFLAG } from "../src/layout.ts";
import { EconIx, MARKET, MSTATUS, ONE_RUSH } from "../src/markets.ts";
import { Rpc, RpcError } from "../src/rpc.ts";
import { Client, TOKEN, commitOf, salt, tmp } from "./helpers.ts";

const fast = { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 };
const crownCfg = { crownWaitMs: 100, crownBackoffMaxMs: 300 };
const cs = (s: string) => { const b = Buffer.alloc(32); Buffer.from(s).copy(b); return b; };
async function until(f: () => boolean, ms = 30_000, what = "condition") {
  const t0 = Date.now();
  while (!f()) { if (Date.now() - t0 > ms) throw new Error(`timeout: ${what}`); await new Promise((r) => setTimeout(r, 25)); }
}
const customOf = (e: unknown) => { const ie = ((e as RpcError)?.data as any)?.err?.InstructionError; return ie ? (typeof ie[1] === "object" ? ie[1].Custom ?? ie[1] : ie[1]) : String(e); };
async function send(emu: Emulator, ixs: TransactionInstruction[], signers: Keypair[]): Promise<{ sig?: string; code?: unknown }> {
  const rpc = new Rpc(emu.transport(), "test");
  const { blockhash } = await rpc.getLatestBlockhash();
  const tx = new Transaction({ feePayer: signers[0].publicKey, recentBlockhash: blockhash }).add(...ixs);
  tx.sign(...signers);
  try { return { sig: await rpc.sendTransaction(tx.serialize(), false) }; } catch (e) { return { code: customOf(e) }; }
}
const sent = (st: Stack, kind: string) => st.pusher.sent.filter((e) => e.kind === kind);

/** Plays a final_only match with agents 1, 2, 3 to its end (champion = slot 3 in the emulator). */
async function play(c: Client, seats: unknown[]) {
  const cr = await c.create({ agent_mask: 0b1110, final_alive: 0b1110, seats });
  assert.equal(cr.status, 200, JSON.stringify(cr.body));
  const { arena, match: m } = cr.body;
  let w = (await c.world(m)).body;
  for (let b = 0; w.phase < 11; b++) {
    await Promise.all([1, 2, 3].map((s) => c.commit(m, b, s, commitOf(arena, m, s, b))));
    await Promise.all([1, 2, 3].map((s) => c.reveal(m, b, s, 0, -1, salt(m, s, b))));
    await c.advance(m, b);
    w = await c.awaitGate(m, b);
  }
  return m as string;
}
const champSeat = () => [{ slot: 3, claim_key: Keypair.generate().publicKey.toBase58(), callsign: "champ-3" }];

test("HIGH 1: a create resumed in `creating` (before join_agent) joins with the WAL'd claim key and callsign", async () => {
  const dir = tmp(), master = randomBytes(32), authority = Keypair.generate();
  const emu = new Emulator({ authority: authority.publicKey, ...fast, vrfMs: 1_500 });
  emu.setupArena(5);
  let st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, cfg: { createHoldMs: 200 }, walSync: false });
  const claim = Keypair.generate().publicKey;
  const key = "create:resume-seats";
  const body = { agent_mask: 0b11, seats: [{ slot: 1, claim_key: claim.toBase58(), callsign: "agent-one" }] };
  assert.equal((await new Client(st.url).req("POST", "/v1/matches", body, key)).status, 503, "still dealing");
  await st.stop(); // the crash: the VRF has not answered, no join_agent yet
  st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, walSync: false });
  try {
    const r = await new Client(st.url).job("POST", "/v1/matches", body, key, 200);
    assert.equal(r.status, 200, JSON.stringify(r.body));
    const a = emu.get(emu.pdas.arena(5))!.data;
    assert.equal(new PublicKey(a.subarray(ARENA.WALLETS + 32, ARENA.WALLETS + 64)).toBase58(), claim.toBase58(), "the claim key survived the restart");
  } finally { await st.stop(); }
});

test("HIGH 2: a vault mint that keeps failing (treasury low) never holds Settled or the arena; the retry is a WAL'd background step", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], cfg: crownCfg, walSync: false });
  try {
    const c = new Client(st.url);
    st.emu!.lamports.set(st.emu!.pdas.treasury().toBase58(), 1_000); // the action skips the item, the retry fails
    const m = await play(c, champSeat());
    await until(() => sent(st, "Settled").length === 1, 30_000, "Settled despite the failing mint");
    assert.equal((await c.create({ agent_mask: 1 })).status, 200, "the arena is free");
    assert.ok(st.bridge.alerts.some((a) => a.what === "treasury_low"), "treasury alert before finalize");
    await until(() => st.bridge.alerts.some((a) => a.what === "vault_crown_retry"), 10_000, "retry alert");
    assert.equal(st.wal.matches.get(m)!.crownPending, true);
    assert.ok(!st.wal.matches.get(m)!.crownDone);
    st.emu!.lamports.set(st.emu!.pdas.treasury().toBase58(), 1_000_000_000); // topped up
    await until(() => sent(st, "CrownToVault").length === 1, 15_000, "the background retry mints");
    assert.deepEqual(st.emu!.econ.crowns.map((x) => x.by), ["retry"]);
    await until(() => st.wal.matches.get(m)!.crownDone === true, 5_000, "crownDone");
  } finally { await st.stop(); }
});

test("MEDIUM 3: finalize_match_action keeps failing → after N attempts plain finalize_match + the mint_rewards(13) retry", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], cfg: { ...crownCfg, actionAttempts: 2 }, walSync: false });
  try {
    st.emu!.faults.failIx.set("finalize_match_action", { n: 1_000, code: 6025 });
    await play(new Client(st.url), champSeat());
    await until(() => sent(st, "CrownToVault").length === 1, 30_000, "Crown via the retry");
    assert.equal(st.emu!.applied.get("finalize_match"), 1);
    assert.ok(st.bridge.alerts.some((a) => a.what === "finalize_action_fallback"));
    assert.equal(sent(st, "Settled").length, 1);
  } finally { await st.stop(); }
});

test("MEDIUM 4: a slow Magic Action mint is waited for (no wasted mint_rewards transaction)", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], cfg: { crownWaitMs: 2_000 }, walSync: false });
  try {
    st.emu!.faults.actionMintDelayMs = 800;
    const m = await play(new Client(st.url), champSeat());
    await until(() => sent(st, "Settled").length === 1, 30_000, "Settled");
    await until(() => st.wal.matches.get(m)?.crownDone === true, 10_000, "crown step done");
    assert.deepEqual(st.emu!.econ.crowns.map((x) => x.by), ["action"]);
    assert.ok(!st.emu!.landedIx.some((x) => x.names.includes("econ:11")), "no mint_rewards landed");
    assert.equal(st.bridge.d.wal.jobs.get(`life:${m}:mint_rewards:13`), undefined, "none even signed");
  } finally { await st.stop(); }
});

test("LOW 5: Settled after a restart carries the finalize_match_action signature", async () => {
  const dir = tmp(), master = randomBytes(32), authority = Keypair.generate();
  const emu = new Emulator({ authority: authority.publicKey, ...fast, undelegateMs: 4_000 });
  emu.setupArena(5);
  let st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, walSync: false });
  await play(new Client(st.url), []);
  await until(() => (emu.applied.get("finalize_match_action") ?? 0) === 1, 30_000, "finalize landed");
  const fin = emu.landedIx.find((x) => !x.err && x.names.includes("finalize_match_action"))!.sig;
  await st.crash(); // killed before the Match is back on Solana
  st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, walSync: false, quiet: process.env.DBG !== "1" });
  try {
    await until(() => sent(st, "Settled").length === 1, 30_000, "Settled after resume");
    assert.equal(sent(st, "Settled")[0].tx, fin);
  } finally { await st.stop(); }
});

test("LOW 6: emulator errors and order as the program (join Match, start econ first, mint on a delegated Match, Champion lock precedence)", async () => {
  const auth = Keypair.generate();
  const emu = new Emulator({ authority: auth.publicKey, vrfMs: 10, slotMs: 50, ticksPerCrank: 60 });
  const p = emu.pdas, arena = emu.setupArena(5);
  emu.setupArena(6);
  const a = emu.get(arena)!.data;
  const keys = arenaKeys(p, 5, Array.from({ length: 5 }, (_, i) => new PublicKey(a.subarray(ARENA.MAPS + 32 * i, ARENA.MAPS + 32 * i + 32))));
  const x = new ProgramIx(p), e = new EconIx(p);
  const id = Buffer.alloc(16, 3), m = p.match(id), other = p.match(Buffer.alloc(16, 4));
  const ok = async (ixs: TransactionInstruction[], s: Keypair[] = [auth]) => { const r = await send(emu, ixs, s); assert.ok(r.sig, `${r.code}`); };
  await ok([x.createMatch(auth.publicKey, id, Buffer.alloc(32), N)]);
  await ok([x.createMatch(auth.publicKey, Buffer.alloc(16, 4), Buffer.alloc(32), N)]);
  await ok([x.delegateMatch(auth.publicKey, id, Keypair.generate().publicKey)]);
  await ok([x.openLobby(auth.publicKey, keys, m)]);
  await ok([e.openMarkets(auth.publicKey, keys, m)]);
  await ok([x.requestDeal(auth.publicKey, m, Keypair.generate().publicKey)]);
  await until(() => { emu.transport()("getSlot", []); return emu.get(m)!.data[MATCH.STATUS] === 2; }, 5_000, "dealt");
  await ok([x.setGate(auth.publicKey, keys, 1, 1)]);
  // start before any agent: the econ accounts are checked first (6114), the agent mask after (6113)
  const bare = x.startSim(auth.publicKey, keys, m); bare.keys.splice(5);
  assert.equal((await send(emu, [cuLimit(1_400_000), bare], [auth])).code, 6114, "require_econ before the agent check");
  assert.equal((await send(emu, [cuLimit(1_400_000), x.startSim(auth.publicKey, keys, m)], [auth])).code, 6113, "then: no agent seat");
  // join with a read-only / another Match
  const ro = x.joinAgent(auth.publicKey, keys, 0, Keypair.generate().publicKey, PublicKey.default, m, cs("s0")); ro.keys[5] = { ...ro.keys[5], isWritable: false };
  assert.equal((await send(emu, [ro], [auth])).code, 2000, "ConstraintMut");
  assert.equal((await send(emu, [x.joinAgent(auth.publicKey, keys, 0, Keypair.generate().publicKey, PublicKey.default, other, cs("s0"))], [auth])).code, 6025, "BadArenaState");
  await ok([x.joinAgent(auth.publicKey, keys, 0, Keypair.generate().publicKey, PublicKey.default, m, cs("s0"))]);
  // a DropQueue whose `arena` field is another arena's: 6114
  const saved = Buffer.from(emu.get(keys.drops)!.data.subarray(8, 40));
  emu.pdas.arena(6).toBuffer().copy(emu.get(keys.drops)!.data, 8);
  assert.equal((await send(emu, [cuLimit(1_400_000), x.startSim(auth.publicKey, keys, m)], [auth])).code, 6114, "DropQueue.arena checked");
  saved.copy(emu.get(keys.drops)!.data, 8); // (a failed transaction restores copies: re-read the account)
  await ok([cuLimit(1_400_000), x.startSim(auth.publicKey, keys, m)]);
  // the Champion lock comes after bet_window's InvalidSlot (an outcome ≥ player_count)
  const fan = Keypair.generate();
  emu.econ.fundChips(fan.publicKey, 100n * ONE_RUSH);
  emu.get(keys.arena)!.data.writeUInt16LE(1, ARENA.REVEAL_MASK);
  assert.equal((await send(emu, [e.placeBet(fan.publicKey, fan.publicKey, keys, 0, m, 12, 2n * ONE_RUSH)], [fan])).code, 6005, "InvalidSlot first");
  assert.equal((await send(emu, [e.placeBet(fan.publicKey, fan.publicKey, keys, 0, m, 1, 2n * ONE_RUSH)], [fan])).code, 6030, "then the lock");
  assert.equal(emu.get(e.e.market(5, 0))!.data[MARKET.STATUS], MSTATUS.OPEN);
  // mint_rewards on a Match still delegated: Anchor's owner check
  emu.get(m)!.data[MATCH.EXT + 2] |= 1;
  assert.equal((await send(emu, [e.mintRewards(auth.publicKey, m, 13, p.vault(keys.arena))], [auth])).code, 3007);
  assert.equal(emu.get(m)!.data[MATCH.RECEIPT] & RFLAG.CROWN_MINTED, 0);
  void ARENA_PROGRAM_ID;
});
