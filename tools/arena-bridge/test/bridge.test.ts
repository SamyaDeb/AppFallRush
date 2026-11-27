// The bridge end to end over the chain emulator (HTTP → bridge → real transactions → emulated program):
// program rules and error mapping (the contract suite's first test, plus CommitMismatch), batching of concurrent seat
// jobs, a restart between advance and gate (resume from chain + the WAL), a lost response, the stuck verdict, the
// ladder without a verdict, RPC outages that are not stuck, create held while the VRF is slow, a whole match settling.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair } from "@solana/web3.js";
import { randomBytes } from "node:crypto";
import { startEmulated, type Stack } from "../src/app.ts";
import { Emulator } from "../src/emulator/chain.ts";
import { ARENA, ARENA_STATUS, MATCH } from "../src/layout.ts";
import { ARENA_PROGRAM_ID } from "../src/ix.ts";
import { Client, TOKEN, commitOf, playBeat, salt, tmp } from "./helpers.ts";

const fast = { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 };
const kinds = (st: Stack) => st.pusher.sent.map((e) => e.kind as string);
async function until(f: () => boolean | Promise<boolean>, ms = 15_000, what = "condition") {
  const t0 = Date.now();
  while (!(await f())) { if (Date.now() - t0 > ms) throw new Error(`timeout: ${what}`); await new Promise((r) => setTimeout(r, 50)); }
}

test("program rules and error mapping (bridge_contract.rs test 1 + CommitMismatch), idempotent advance", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, walSync: false });
  try {
    const c = new Client(st.url);
    const bad = await new Client(st.url, "wrong-token-wrong-token").create({ agent_mask: 1 });
    assert.equal(bad.status, 401);
    const cr = await c.create({ agent_mask: 0xfff, window_ms: 10_000 });
    assert.equal(cr.status, 200, JSON.stringify(cr.body));
    const { arena, match: m } = cr.body;
    assert.equal(cr.body.core_version, 3);
    assert.match(cr.body.seed, /^[0-9a-f]{64}$/);
    const w0 = (await c.world(m)).body;
    assert.deepEqual([w0.core_version, w0.beat, w0.gate_reached, w0.elig_mask], [3, 0, true, 0xfff]);
    assert.equal(Buffer.from(w0.world_b64, "base64").length, 2037);
    assert.deepEqual((await c.commit(m, 1, 0, commitOf(arena, m, 0, 1))).body, { error: { code: 6101, name: "WrongBeat", expected: 0 } });
    assert.equal((await c.commit(m, 0, 12, commitOf(arena, m, 0, 0))).body.error.name, "SlotOut");
    assert.equal((await c.commit(m, 0, 0, commitOf(arena, m, 0, 0))).status, 200);
    assert.equal((await c.reveal(m, 0, 0, 0, -1, salt(m, 0, 0))).body.error.name, "RevealNotOpen");
    await Promise.all(Array.from({ length: 11 }, (_, i) => c.commit(m, 0, i + 1, commitOf(arena, m, i + 1, 0))));
    assert.equal((await c.reveal(m, 0, 0, 0, -1, salt(m, 0, 9))).body.error.name, "BadRevealHash");
    assert.equal((await c.reveal(m, 0, 0, 0, -1, salt(m, 0, 0))).status, 200);
    // a commit with another value for a committed seat, under a new key: the ring holds another commitment
    const mis = await c.job("POST", `/v1/matches/${m}/commit`, { beat: 0, slot: 3, commit: "00".repeat(32) }, `other:${m}:0:3`);
    assert.deepEqual([mis.status, mis.body.error.name], [409, "CommitMismatch"]);
    const adv = await c.advance(m, 0);
    assert.equal(adv.status, 200);
    assert.deepEqual((await c.advance(m, 0)).body, adv.body, "same key → the first response");
    for (let i = 0; i < 2; i++) assert.deepEqual((await c.commit(m, 5, 0, commitOf(arena, m, 0, 5))).body.error, { code: 6101, name: "WrongBeat", expected: 1 });
    const g = await c.awaitGate(m, 0);
    assert.deepEqual([g.beat, g.gate_reached], [1, true]);
    assert.equal((await c.world("11111111111111111111111111111111")).status, 404);
    assert.equal(st.emu!.applied.get("advance_beat"), 1, "applied once");
    // the batches: 12 concurrent commits would be 5+5+2; here 1 + 11 concurrent → 1, then 5, 5, 1
    const sizes = st.bridge.matches.get(m)!.stats.batch.sizes;
    assert.ok(sizes.slice(1, 3).every((n) => n === 5), `batched ${sizes}`);
  } finally { await st.stop(); }
});

test("a restart between advance and gate resumes from the chain; stored and lost responses come back with their tx", async () => {
  const dir = tmp(), master = randomBytes(32), authority = Keypair.generate();
  const emu = new Emulator({ authority: authority.publicKey, ...fast });
  emu.setupArena(5);
  let st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, walSync: false });
  const c0 = new Client(st.url);
  const { arena, match: m } = (await c0.create({ agent_mask: 0b111, window_ms: 10_000 })).body;
  const firstCommit = await c0.commit(m, 0, 0, commitOf(arena, m, 0, 0));
  await Promise.all([1, 2].map((s) => c0.commit(m, 0, s, commitOf(arena, m, s, 0))));
  for (const s of [0, 1, 2]) assert.equal((await c0.reveal(m, 0, s, 0, -1, salt(m, s, 0))).status, 200);
  emu.faults.stall = true; // the beat cannot reach its gate before the "crash"
  assert.equal((await c0.advance(m, 0)).status, 200);
  await st.stop(); // the process dies between advance and gate
  emu.faults.stall = false;
  st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, walSync: false });
  try {
    const c = new Client(st.url);
    const g = await c.awaitGate(m, 0);
    assert.equal(g.beat, 1, "resumed: cranked to the gate");
    assert.ok(kinds(st).includes("GateReached"));
    assert.deepEqual((await c.commit(m, 0, 0, commitOf(arena, m, 0, 0))).body, firstCommit.body, "stored response across the restart (same key and body)");
    // a lost response: the commit lands, the response is never stored (no `done`); the retry finds it in the ring
    const ctx = st.bridge.matches.get(m)!;
    const direct = await st.bridge.commit(m, `commit:${m}:1:0`, { beat: 1, slot: 0, commit: commitOf(arena, m, 0, 1).toString("hex") });
    assert.equal(st.wal.response(`commit:${m}:1:0`), undefined);
    const retry = await c.commit(m, 1, 0, commitOf(arena, m, 0, 1));
    assert.deepEqual([retry.status, retry.body.tx], [200, direct.tx], "the landed commit's own signature, from the WAL");
    assert.equal(emu.applied.get("commit_intent"), 4, "applied once");
    assert.ok(ctx.state === "running");
  } finally { await st.stop(); }
});

test("stuck verdict: every rung to 1000 lands out of compute → abort_match, crank, abort_arena, Aborted", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 0b11, window_ms: 10_000 })).body;
    st.emu!.faults.heavy.set(60, 0); // tick 60 never fits (rush-core C1)
    for (const s of [0, 1]) await c.commit(m, 0, s, commitOf(arena, m, s, 0));
    for (const s of [0, 1]) await c.reveal(m, 0, s, 0, -1, salt(m, s, 0));
    assert.equal((await c.advance(m, 0)).status, 200);
    await until(() => kinds(st).includes("Aborted"), 15_000, "Aborted");
    const ab = st.pusher.sent.find((e) => e.kind === "Aborted")!;
    assert.equal(ab.reason, "stuck");
    assert.equal(ab.tick, 60);
    const a = st.emu!.get(st.bridge.matches.get(m)!.keys.arena)!.data;
    assert.equal(a[ARENA.STATUS], ARENA_STATUS.ABORTED);
    assert.equal(st.emu!.get(m)!.data[MATCH.STATUS], 6, "Match Aborted");
    const cu = st.bridge.matches.get(m)!.stats.cuOuts;
    assert.ok(cu.every((n) => n >= 1) && cu[3] >= 2, `every rung ran out: ${cu}`);
    // released from chain state: the arena is not RUNNING, its Match is Aborted and back on Solana
    await until(() => st.emu!.get(m)!.owner === ARENA_PROGRAM_ID.toBase58(), 10_000, "finalized");
    assert.equal(st.emu!.get(m)!.data[MATCH.STATUS], 6);
    assert.equal((await c.create({ agent_mask: 1 })).status, 200, "the arena is leased again");
  } finally { await st.stop(); }
});

test("ladder without a verdict: a heavy tick fits at 2250 → the ladder steps down, the beat reaches its gate", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 0b11, window_ms: 10_000 })).body;
    st.emu!.faults.heavy.set(60, 2250);
    const g = await playBeat(c, arena, m, 0, 0b11);
    assert.equal(g.beat, 1);
    const ctx = st.bridge.matches.get(m)!;
    assert.ok(ctx.stats.ladderDrops >= 2 && ctx.stats.lowestBudget <= 2250, JSON.stringify(st.bridge.summary(ctx)));
    assert.ok(!kinds(st).includes("Aborted"));
  } finally { await st.stop(); }
});

test("RPC outage while cranking (timeouts, 429s) is retried, never a stall verdict", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: { ...fast, ticksPerCrank: 20 }, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 0b1, window_ms: 10_000 })).body;
    await c.commit(m, 0, 0, commitOf(arena, m, 0, 0));
    await c.reveal(m, 0, 0, 0, -1, salt(m, 0, 0));
    assert.equal((await c.advance(m, 0)).status, 200);
    st.emu!.faults.heavy.set(20, 1000); // a heavy tick: CU-outs happen at 6000 / 4500 / 2250 during the outage
    st.emu!.faults.timeouts = 40; st.emu!.faults.rate429 = 40;
    const g = await c.awaitGate(m, 0, 30_000);
    assert.equal(g.beat, 1);
    assert.ok(!kinds(st).includes("Aborted"));
    const ctx = st.bridge.matches.get(m)!;
    assert.ok(ctx.stats.ladderDrops >= 1, `the heavy tick was met: ${JSON.stringify(st.bridge.summary(ctx))}`);
  } finally { await st.stop(); }
});

test("create while the VRF is slow: 503 within the hold, the retry with the same key joins: one match", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: { ...fast, vrfMs: 1_500 }, cfg: { createHoldMs: 300 }, walSync: false });
  try {
    const c = new Client(st.url);
    const key = "create:slowvrf";
    const first = await c.req("POST", "/v1/matches", { agent_mask: 0xfff, window_ms: 10_000 }, key);
    assert.equal(first.status, 503);
    const again = await c.job("POST", "/v1/matches", { agent_mask: 0xfff, window_ms: 10_000 }, key, 100);
    assert.equal(again.status, 200);
    assert.equal(st.emu!.applied.get("create_match"), 1);
    assert.equal(st.emu!.applied.get("start_sim"), 1);
    const other = await c.create({ agent_mask: 1, window_ms: 0 });
    assert.equal(other.status, 200);
    assert.notEqual(other.body.arena, again.body.arena, "the second match leases the second arena");
    const third = await c.req("POST", "/v1/matches", { agent_mask: 1 }, "create:third");
    assert.deepEqual([third.status, third.body.error.name], [503, "Busy"], "the pool is full");
    assert.equal((await c.create({ agent_mask: 0 })).body.error.name, "GateBadArg");
    assert.equal((await c.create({ agent_mask: 7, final_alive: 3 })).body.error.name, "GateBadArg", "final_alive needs exactly 3 slots");
  } finally { await st.stop(); }
});

test("a whole final_only match: decisions pipelined, DONE → end_sim → finalize → Settled; the arena is free again", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const cr = await c.create({ agent_mask: 0b111, window_ms: 10_000, final_alive: 0b111 });
    assert.equal(cr.status, 200);
    const { arena, match: m } = cr.body;
    let w = (await c.world(m)).body;
    for (let b = 0; w.phase < 11; b++) w = await playBeat(c, arena, m, b, w.elig_mask);
    assert.equal(w.beat, 24);
    assert.equal((await c.advance(m, 24)).body.error.name, "MatchOver");
    await until(() => kinds(st).includes("Settled"), 15_000, "Settled");
    const s = st.pusher.sent.find((e) => e.kind === "Settled")!;
    assert.equal(s.champion, 3);
    assert.ok(typeof s.tx === "string" && s.tx.length > 40);
    const k = kinds(st);
    assert.deepEqual([k.filter((x) => x === "BeatAdvanced").length, k.filter((x) => x === "GateReached").length, k.filter((x) => x === "GatedStart").length], [24, 24, 1]);
    assert.ok(st.pusher.sent.filter((e) => e.kind === "BeatAdvanced").every((e) => typeof e.deadline_slot === "number"));
    await until(() => st.emu!.get(m)!.owner === ARENA_PROGRAM_ID.toBase58(), 10_000, "back on Solana");
    const next = await c.create({ agent_mask: 1 });
    assert.equal(next.status, 200, "the arena is leased again once its Match is Completed and back on Solana");
    assert.equal(st.emu!.applied.get("start_final"), 1);
  } finally { await st.stop(); }
});
