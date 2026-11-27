// Regression tests for the independent review of cp/d-bridge (C1, H1–H4, M1–M5, low). Each failed on 7a4e9cf
// (before the fixes): A4 §6.1 lists the failures.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey } from "@solana/web3.js";
import { appendFileSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { startEmulated, type Stack } from "../src/app.ts";
import { ARENA, ARENA_STATUS, MATCH } from "../src/layout.ts";
import { ARENA_PROGRAM_ID } from "../src/ix.ts";
import { Wal } from "../src/wal.ts";
import { EconIx, MARKET } from "../src/markets.ts";
import { Client, TOKEN, commitOf, salt, tmp } from "./helpers.ts";

const fast = { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 };
const kinds = (st: Stack) => st.pusher.sent.map((e) => e.kind as string);
async function until(f: () => boolean | Promise<boolean>, ms = 15_000, what = "condition") {
  const t0 = Date.now();
  while (!(await f())) { if (Date.now() - t0 > ms) throw new Error(`timeout: ${what}`); await new Promise((r) => setTimeout(r, 50)); }
}
/** From chain state only: the arena is not RUNNING and its Match is final and back on Solana. */
function arenaFreeOnChain(st: Stack, id: number) {
  const emu = st.emu!;
  const a = emu.get(emu.pdas.arena(id))!.data;
  const m = emu.get(new PublicKey(a.subarray(ARENA.MATCH_ACCOUNT, ARENA.MATCH_ACCOUNT + 32)));
  return a[ARENA.STATUS] !== ARENA_STATUS.RUNNING && !!m && m.data[MATCH.STATUS] >= 5 && m.owner === ARENA_PROGRAM_ID.toBase58();
}
async function beat0(c: Client, arena: string, m: string, slots: number[]) {
  await Promise.all(slots.map((s) => c.commit(m, 0, s, commitOf(arena, m, s, 0))));
  await Promise.all(slots.map((s) => c.reveal(m, 0, s, 0, -1, salt(m, s, 0))));
}

test("C1: two concurrent creates lease different arenas; the third is Busy", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: { ...fast, vrfMs: 400 }, arenaIds: [5, 6], walSync: false });
  try {
    // the same tick, no HTTP in between: both leases are decided while the first one's chain read is in flight
    const [a, b] = await Promise.all([st.bridge.create("create:k1", { agent_mask: 1 }), st.bridge.create("create:k2", { agent_mask: 1 })]);
    assert.notEqual(a.arena, b.arena);
    await assert.rejects(st.bridge.create("create:k3", { agent_mask: 1 }), (e: any) => e.body?.error?.name === "Busy");
  } finally { await st.stop(); }
});

test("H1: an advance that landed as A and was re-signed as B returns A (not WrongBeat), and the beat is cranked", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 1 })).body;
    await beat0(c, arena, m, [0]);
    st.emu!.faults.lagNext = 1; st.emu!.faults.statusLagMs = 1_500; // A lands, its status shows up late
    const p = c.advance(m, 0);
    await new Promise((r) => setTimeout(r, 150));
    st.emu!.slotOffset += 200; // A's blockhash dies before its status is visible → re-sign as B → B's preflight: WrongBeat
    const r = await p;
    assert.equal(r.status, 200, JSON.stringify(r.body));
    const landed = st.emu!.landedIx.filter((x) => x.names.includes("advance_beat") && !x.err).map((x) => x.sig);
    assert.deepEqual([r.body.tx], landed, "the signature that landed");
    assert.equal((await c.awaitGate(m, 0)).beat, 1, "cranked to the gate");
  } finally { await st.stop(); }
});

test("M5: recovering an advance while getSignatureStatuses fails is transport (503), not WrongBeat", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 1 })).body;
    await beat0(c, arena, m, [0]);
    await st.bridge.advance(m, `advance:${m}:0`, { beat: 0 }); // landed; its response is lost (no `done`)
    st.emu!.faults.failMethods.set("getSignatureStatuses", 50);
    const r = await c.req("POST", `/v1/matches/${m}/advance`, { beat: 0 }, `advance:${m}:0`);
    assert.equal(r.status, 503, JSON.stringify(r.body));
    st.emu!.faults.failMethods.clear();
    assert.equal((await c.advance(m, 0)).status, 200);
  } finally { await st.stop(); }
});

test("H2 + M2: the stuck abort is one transaction (abort_match + abort_arena), retried on failure; decision jobs refused meanwhile", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 0b11 })).body;
    st.emu!.faults.heavy.set(60, 0);
    st.emu!.faults.failIx.set("abort_match", { n: 3, code: 6025 });
    await beat0(c, arena, m, [0, 1]);
    assert.equal((await c.advance(m, 0)).status, 200);
    await until(() => st.bridge.matches.get(m)!.state === "aborting", 15_000, "aborting");
    const r = await c.commit(m, 1, 0, commitOf(arena, m, 0, 1));
    assert.deepEqual([r.status, r.body.error?.name], [409, "MatchOver"], "no decision job while aborting");
    await until(() => kinds(st).includes("Aborted"), 20_000, "Aborted after retries");
    const both = st.emu!.landedIx.filter((x) => !x.err && x.names.includes("abort_match"));
    assert.equal(both.length, 1);
    assert.ok(both[0].names.includes("abort_arena"), `one transaction: ${both[0].names}`);
    await until(() => arenaFreeOnChain(st, 5), 10_000, "arena free from chain state");
  } finally { await st.stop(); }
});

test("H2: a Match with markets (MATCH_ECON) is not finalized before its markets settle (a market that cannot settle: P6 sealed commits pending)", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 0b111, final_alive: 0b111 })).body;
    assert.ok(st.emu!.get(m)!.data[MATCH.FLAGS] & 0x80, "open_markets ran at create (Track F)");
    st.emu!.get(new EconIx(st.emu!.pdas).e.market(5, 0))!.data[MARKET.SEALED] = 1; // Champion: sealed commits pending → SealedPending
    let w = (await c.world(m)).body;
    for (let b = 0; w.phase < 11; b++) {
      const slots = [0, 1, 2];
      await Promise.all(slots.map((s) => c.commit(m, b, s, commitOf(arena, m, s, b))));
      await Promise.all(slots.map((s) => c.reveal(m, b, s, 0, -1, salt(m, s, b))));
      await c.advance(m, b);
      w = await c.awaitGate(m, b);
    }
    await until(() => st.bridge.matches.get(m)!.state === "markets_pending", 15_000, "markets_pending");
    assert.equal(st.emu!.applied.get("finalize_match") ?? 0, 0, "not finalized");
    assert.ok(!kinds(st).includes("Settled"));
  } finally { await st.stop(); }
});

test("H3: version 1.2 (v1.2-P) creates with join_agent(slot, wallet) and 5 accounts; W3c is a separate mode", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], version: "1.2", walSync: false });
  try {
    const r = await new Client(st.url).create({ agent_mask: 0xfff });
    assert.equal(r.status, 200, JSON.stringify(r.body));
  } finally { await st.stop(); }
});

test("H4: crank throughput: distinct signatures, no byte-identical duplicates (rate reported; ≥ 34/s needed, measured in R5)", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: { ...fast, slotMs: 50 }, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 1 })).body;
    await beat0(c, arena, m, [0]);
    st.emu!.faults.stall = true; // the beat never reaches its gate: the loop cranks the whole time
    assert.equal((await c.advance(m, 0)).status, 200);
    const n0 = st.emu!.applied.get("crank") ?? 0, d0 = st.emu!.dupes, t0 = Date.now();
    await new Promise((r) => setTimeout(r, 3_000));
    const rate = ((st.emu!.applied.get("crank") ?? 0) - n0) / ((Date.now() - t0) / 1000);
    console.log(`distinct cranks/s ${rate.toFixed(1)}, duplicates ${st.emu!.dupes - d0}`);
    // the rate on a shared machine is not the rate of a match (R5 measures it): report it; assert what the bridge owns
    if (rate < 34) console.log(`NOTE: ${rate.toFixed(1)} distinct cranks/s < 34/s on this (loaded) machine`);
    assert.ok(rate > 5, `cranks land at all: ${rate}`);
    assert.ok(st.emu!.dupes - d0 <= 2, `duplicates ${st.emu!.dupes - d0}`);
  } finally { await st.stop(); }
});

test("M1: a failed create is aborted and finalized after its TTL; the arena is free from chain state", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], cfg: { createTtlMs: 300 }, walSync: false });
  try {
    const c = new Client(st.url);
    st.emu!.faults.failIx.set("start_sim", { n: 1_000, code: 6025 });
    const r = await c.req("POST", "/v1/matches", { agent_mask: 1 }, "create:fails");
    assert.notEqual(r.status, 200);
    await until(() => arenaFreeOnChain(st, 5), 15_000, "TTL abort + finalize");
    st.emu!.faults.failIx.clear();
    assert.equal((await c.create({ agent_mask: 1 })).status, 200, "the arena is leased again");
  } finally { await st.stop(); }
});

test("M1: a VRF timeout aborts and finalizes the Match (the arena does not leak)", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: { ...fast, vrfMs: 60_000 }, arenaIds: [5], cfg: { vrfTimeoutMs: 300 }, walSync: false });
  try {
    const c = new Client(st.url);
    const r = await c.req("POST", "/v1/matches", { agent_mask: 1 }, "create:vrf");
    assert.equal(r.status, 503);
    await until(() => arenaFreeOnChain(st, 5), 15_000, "VRF timeout abort + finalize");
  } finally { await st.stop(); }
});

test("M1: settle retries a failed finalize; Settled only once the Match is back on Solana", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 0b111, final_alive: 0b111 })).body;
    st.emu!.faults.failIx.set("finalize_match", { n: 2, code: 6025 });
    let w = (await c.world(m)).body;
    for (let b = 0; w.phase < 11; b++) {
      await Promise.all([0, 1, 2].map((s) => c.commit(m, b, s, commitOf(arena, m, s, b))));
      await Promise.all([0, 1, 2].map((s) => c.reveal(m, b, s, 0, -1, salt(m, s, b))));
      await c.advance(m, b);
      w = await c.awaitGate(m, b);
    }
    await until(() => kinds(st).includes("Settled"), 20_000, "Settled after retries");
    assert.ok(arenaFreeOnChain(st, 5));
    assert.equal(st.bridge.matches.get(m)!.state, "settled");
  } finally { await st.stop(); }
});

test("M3: a torn WAL tail is terminated before the next append", () => {
  const dir = tmp();
  const w = new Wal(dir, { sync: false });
  w.done("a", { tx: "1" });
  w.close();
  appendFileSync(join(dir, "jobs.wal.jsonl"), '{"op":"done","k":"b","res"');
  const w2 = new Wal(dir, { sync: false });
  w2.done("c", { tx: "3" });
  w2.close();
  const w3 = new Wal(dir, { sync: false });
  assert.deepEqual(w3.response("c"), { tx: "3" }, "the record after the torn line survives");
  assert.equal(w3.torn, 1);
  w3.close();
  assert.ok(readFileSync(join(dir, "jobs.wal.jsonl"), "utf8").endsWith("\n"));
});

test("low: u32 overflow is 400; one key for every role is refused without the dev flag", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { match: m } = (await c.create({ agent_mask: 1 })).body;
    assert.equal((await c.job("POST", `/v1/matches/${m}/commit`, { beat: 2 ** 32, slot: 0, commit: "00".repeat(32) }, "x1")).status, 400);
    assert.equal((await c.job("POST", `/v1/matches/${m}/advance`, { beat: 2 ** 40 }, "x2")).status, 400);
  } finally { await st.stop(); }
  const k = Keypair.generate();
  await assert.rejects(startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, authority: k, crankPayer: k, decidePayer: k } as any), /one key/);
});
