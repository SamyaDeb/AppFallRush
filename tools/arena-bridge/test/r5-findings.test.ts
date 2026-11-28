// R5 dry-run findings for the bridge (cp-r5 docs/proof/A4-bridge.md §9.5): B1 a separate decision payer broke
// request_deal on the rollup; B5 a failed undelegation (finalize landed, the Match never back on Solana: Custom 3007 on
// every retry) turned finish into an endless finalize retry. B2-B4: see the B2 / B3 / B4 tests below and test/final.test.ts.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey, Transaction } from "@solana/web3.js";
import { randomBytes } from "node:crypto";
import { bridgeConfigFromEnv, startEmulated, w3cFromEnv } from "../src/app.ts";
import { Emulator } from "../src/emulator/chain.ts";
import { ARENA } from "../src/layout.ts";
import { Rpc, RpcError } from "../src/rpc.ts";
import { ARENA_PROGRAM_ID, IX_BY_DISC, Pdas, ProgramIx, arenaKeys } from "../src/ix.ts";
import { Client, TOKEN, commitOf, salt, tmp } from "./helpers.ts";

const fast = { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 };
async function until(f: () => boolean, ms = 30_000, what = "condition") {
  const t0 = Date.now();
  while (!f()) { if (Date.now() - t0 > ms) throw new Error(`timeout: ${what}`); await new Promise((r) => setTimeout(r, 25)); }
}

test("B1: with distinct authority / decision / crank payers the create works: authority-writable rollup instructions go on the authority lane", async () => {
  const authority = Keypair.generate(), decide = Keypair.generate(), crank = Keypair.generate();
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], authority, decidePayer: decide, crankPayer: crank, walSync: false });
  try {
    const r = await new Client(st.url).create({ agent_mask: 0b11 });
    assert.equal(r.status, 200, JSON.stringify(r.body));
    // the rule the emulator enforces (the rollup's): request_deal paid by another key than its writable authority
    const emu = st.emu!, rpc = new Rpc(emu.transport(), "t");
    const m = emu.pdas.match(Buffer.alloc(16, 5));
    const { blockhash } = await rpc.getLatestBlockhash();
    const tx = new Transaction({ feePayer: decide.publicKey, recentBlockhash: blockhash }).add(new ProgramIx(emu.pdas).requestDeal(authority.publicKey, m, Keypair.generate().publicKey));
    tx.sign(decide, authority);
    await assert.rejects(rpc.sendTransaction(tx.serialize(), false), (e) => e instanceof RpcError && /InvalidWritableAccount/.test(e.message));
  } finally { await st.stop(); }
});

test("B1: only authority-writable rollup instructions take the authority lane; the read-only lifecycle keeps the decision lane", async () => {
  const authority = Keypair.generate(), decide = Keypair.generate(), crank = Keypair.generate();
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], authority, decidePayer: decide, crankPayer: crank, walSync: false });
  try {
    const seen: Record<string, string[]> = { authority: [], decide: [] };
    const name = (ix: any) => IX_BY_DISC.get(Buffer.from(ix.data.subarray(0, 8)).toString("hex"));
    for (const lane of [st.bridge.d.lanes.auth!, st.bridge.d.lanes.decide]) {
      const exec = lane.exec.bind(lane);
      lane.exec = (ixs, ...rest) => { seen[lane.name].push(...ixs.map(name).filter((n): n is NonNullable<typeof n> => !!n)); return exec(ixs, ...rest); };
    }
    const r = await new Client(st.url).create({ agent_mask: 0b11 });
    assert.equal(r.status, 200, JSON.stringify(r.body));
    assert.ok(seen.authority.includes("request_deal"), `authority lane: ${seen.authority}`);
    for (const n of ["open_lobby", "set_gate", "join_agent", "start_sim"]) {
      assert.ok(!seen.authority.includes(n), `${n} must not use the authority lane`);
    }
    assert.ok(seen.decide.includes("open_lobby") && seen.decide.includes("join_agent"), `decision lane: ${seen.decide}`);
  } finally { await st.stop(); }
});

async function toDone(c: Client) {
  const { arena, match: m } = (await c.create({ agent_mask: 0b1110, final_alive: 0b1110 })).body;
  let w = (await c.world(m)).body;
  for (let b = 0; w.phase < 11; b++) {
    await Promise.all([1, 2, 3].map((s) => c.commit(m, b, s, commitOf(arena, m, s, b))));
    await Promise.all([1, 2, 3].map((s) => c.reveal(m, b, s, 0, -1, salt(m, s, b))));
    await c.advance(m, b);
    w = await c.awaitGate(m, b);
  }
  return m as string;
}

test("B5: a failed undelegation (finalize landed, the Match never back) is waited for, never re-sent; ALERT_undelegation_stuck", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], cfg: { undelegationAlertMs: 1_500, ownerPollMs: 5 }, walSync: false });
  try {
    st.emu!.faults.undelegationFails = true;
    const m = await toDone(new Client(st.url));
    await until(() => st.bridge.alerts.some((a) => a.what === "undelegation_stuck" && a.m === m), 30_000, "alert");
    await new Promise((r) => setTimeout(r, 1_500));
    assert.equal(st.emu!.ixAttempts.get("finalize_match_action"), 1, "one finalize, no retry storm (3007 each before)");
    assert.equal(st.emu!.ixAttempts.get("finalize_match") ?? 0, 0);
    assert.ok(!st.pusher.sent.some((e) => e.kind === "Settled"), "not settled while the Match is not on Solana");
    assert.equal(st.bridge.alerts.filter((a) => a.what === "undelegation_stuck").length, 1, "alerted once");
  } finally { await st.stop(); }
});

test("B5: a finalize answered Custom 3007 (the Match already undelegating) is not re-sent and is not an action failure", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], cfg: { undelegationAlertMs: 1_000, ownerPollMs: 5, actionAttempts: 2 }, walSync: false });
  try {
    st.emu!.faults.undelegationFails = true;
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 0b1110, final_alive: 0b1110 })).body;
    st.emu!.markUndelegating(m); // someone else's finalize started the undelegation (or our signature was lost)
    let w = (await c.world(m)).body;
    for (let b = 0; w.phase < 11; b++) {
      await Promise.all([1, 2, 3].map((s) => c.commit(m, b, s, commitOf(arena, m, s, b))));
      await Promise.all([1, 2, 3].map((s) => c.reveal(m, b, s, 0, -1, salt(m, s, b))));
      await c.advance(m, b);
      w = await c.awaitGate(m, b);
    }
    await until(() => st.bridge.alerts.some((a) => a.what === "undelegation_stuck"), 30_000, "alert");
    await new Promise((r) => setTimeout(r, 1_500));
    assert.equal(st.emu!.ixAttempts.get("finalize_match_action"), 1, "one attempt (3007), then waiting");
    assert.equal(st.emu!.ixAttempts.get("finalize_match") ?? 0, 0, "3007 is not a reason for the plain-finalize fallback");
    assert.ok(!st.bridge.alerts.some((a) => a.what === "finalize_action_fallback"));
  } finally { await st.stop(); }
});

test("B2: ARENA_W3C from the environment selects the W3c build (join_agent + callsign + Match, econ accounts on the gated starts)", async () => {
  assert.equal(bridgeConfigFromEnv({}).w3c, true, "the final program is the default");
  assert.equal(bridgeConfigFromEnv({ ARENA_W3C: "1" }).w3c, true);
  assert.equal(bridgeConfigFromEnv({ ARENA_W3C: "0" }).w3c, false);
  assert.equal(bridgeConfigFromEnv({ ARENA_JOIN_LEGACY: "1" }).w3c, false);
  assert.equal(bridgeConfigFromEnv({ ARENA_W3C: "1", ARENA_JOIN_LEGACY: "1" }).w3c, true, "ARENA_W3C wins");
  assert.throws(() => w3cFromEnv({ ARENA_W3C: "yes" }), /ARENA_W3C/);
  // what the R5 harness shim used to patch in (r5/bridge-shim.ts, removed): the builders carry it under w3c
  const p = new Pdas(ARENA_PROGRAM_ID), k = arenaKeys(p, 5, Array.from({ length: 5 }, () => Keypair.generate().publicKey)), m = p.match(Buffer.alloc(16, 1)), auth = Keypair.generate().publicKey;
  const x = new ProgramIx(p, "1.2", bridgeConfigFromEnv({ ARENA_W3C: "1" }).w3c);
  assert.equal(x.startSim(auth, k, m).keys.length, 5 + 6, "start_sim: + drop_queue, market_0..4");
  assert.equal(x.startFinal(auth, k, m, [0, 1, 2]).keys.length, 5 + 6, "start_final: + drop_queue, market_0..4");
  assert.deepEqual(x.startSim(auth, k, m).keys.slice(5).map((a) => a.pubkey.toBase58()), [k.drops, ...k.markets].map((a) => a.toBase58()));
  const j = x.joinAgent(auth, k, 1, Keypair.generate().publicKey, Keypair.generate().publicKey, m, Buffer.from("seat-1"));
  assert.deepEqual([j.keys.length, j.keys[5].pubkey.toBase58(), j.data.length], [6, m.toBase58(), 8 + 1 + 32 + 32]);
});

test("FIN-01: a create resumed after a restart with a changed claim key is refused (409 SeatsMismatch), never joined with mixed keys", async () => {
  const dir = tmp(), master = randomBytes(32), authority = Keypair.generate();
  const emu = new Emulator({ authority: authority.publicKey, ...fast, vrfMs: 1_500 });
  emu.setupArena(5);
  let st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, cfg: { createHoldMs: 200 }, walSync: false });
  const claim = Keypair.generate().publicKey, other = Keypair.generate().publicKey;
  const key = "create:fin01-seats";
  const body = (k: PublicKey) => ({ agent_mask: 0b11, seats: [{ slot: 1, claim_key: k.toBase58(), callsign: "house-1" }] });
  assert.equal((await new Client(st.url).req("POST", "/v1/matches", body(claim), key)).status, 503, "still dealing");
  await st.stop(); // the restart: the VRF has not answered, no join_agent yet
  st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, walSync: false });
  try {
    const c = new Client(st.url);
    const bad = await c.req("POST", "/v1/matches", body(other), key);
    assert.equal(bad.status, 409, JSON.stringify(bad.body));
    assert.equal(bad.body.error.name, "SeatsMismatch");
    const noCs = await c.req("POST", "/v1/matches", { agent_mask: 0b11, seats: [{ slot: 1, claim_key: claim.toBase58(), callsign: "house-x" }] }, key);
    assert.equal(noCs.status, 409, "a changed callsign too");
    assert.equal((st.wal.matches.get(st.emu!.pdas.match(st.bridge.d.seats.matchId(key)).toBase58()) as any).seats[0].claimKey, claim.toBase58(), "the WAL seats are not overwritten");
    const r = await c.job("POST", "/v1/matches", body(claim), key, 200);
    assert.equal(r.status, 200, JSON.stringify(r.body));
    const a = emu.get(emu.pdas.arena(5))!.data;
    assert.equal(new PublicKey(a.subarray(ARENA.WALLETS + 32, ARENA.WALLETS + 64)).toBase58(), claim.toBase58(), "joined with the first request's key");
  } finally { await st.stop(); }
});

test("B1: the authority lane fails over to an authority lane on the crank RPC; both are in Lanes.stats()", async () => {
  const authority = Keypair.generate();
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], authority, walSync: false });
  try {
    const l = st.bridge.d.lanes;
    assert.ok(l.auth && l.authCrank, "two authority lanes");
    assert.ok(l.auth!.payer.publicKey.equals(authority.publicKey) && l.authCrank!.payer.publicKey.equals(authority.publicKey), "both paid by the authority");
    assert.equal(l.for("auth"), l.auth);
    l.auth!.fails = 5; // down
    assert.equal(l.for("auth"), l.authCrank, "down → the crank RPC's authority lane");
    const m = st.emu!.pdas.match(Buffer.alloc(16, 9));
    assert.equal(st.bridge.lifeLane([new ProgramIx(st.emu!.pdas).requestDeal(authority.publicKey, m, Keypair.generate().publicKey)]), l.authCrank, "decide() routes to it");
    l.auth!.fails = 0;
    assert.deepEqual(l.stats().map((x) => x.lane), ["crank", "decide", "authority", "authority-crank"]);
  } finally { await st.stop(); }
});

test("B5: 3007 counts only at the finalize instruction's index (and from the outcome, not a message)", async () => {
  const { finalizeAnswered3007 } = await import("../src/bridge.ts");
  const err = (i: number, code: unknown) => ({ outcome: { err: { InstructionError: [i, code] } } });
  assert.equal(finalizeAnswered3007(err(1, { Custom: 3007 }), 1), true);
  assert.equal(finalizeAnswered3007(err(0, { Custom: 3007 }), 1), false, "another instruction's 3007");
  assert.equal(finalizeAnswered3007(err(1, { Custom: 30070 }), 1), false);
  assert.equal(finalizeAnswered3007(err(1, { Custom: 6002 }), 1), false);
  assert.equal(finalizeAnswered3007(new Error('finalize_match: {"InstructionError":[0,{"Custom":3007}]}'), 0), false, "no outcome: not trusted");
  assert.equal(finalizeAnswered3007({ outcome: { err: { Transport: "x" } } }, 0), false);
});

test("B5: a restart mid-undelegation keeps the alert clock (WAL undelegatingSince) and alerts once", async () => {
  const dir = tmp(), master = randomBytes(32), authority = Keypair.generate();
  const emu = new Emulator({ authority: authority.publicKey, ...fast });
  emu.setupArena(5);
  const cfg = { undelegationAlertMs: 6_000, ownerPollMs: 5 };
  let st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, cfg, walSync: false });
  emu.faults.undelegationFails = true;
  const m = await toDone(new Client(st.url));
  await until(() => Number(st.wal.matches.get(m)?.undelegatingSince ?? 0) > 0, 30_000, "undelegatingSince in the WAL");
  const since = Number(st.wal.matches.get(m)!.undelegatingSince);
  await new Promise((r) => setTimeout(r, 3_500));
  await st.crash(); // mid-undelegation, before the alert
  st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, cfg, walSync: false });
  try {
    await until(() => st.bridge.alerts.some((a) => a.what === "undelegation_stuck"), 30_000, "alert after the restart");
    const at = st.bridge.alerts.find((a) => a.what === "undelegation_stuck")!.at;
    assert.ok(at - since < 9_000, `alerted ${at - since} ms after the undelegation started (want < 9000: the clock must survive the restart)`);
    assert.equal(Number(st.wal.matches.get(m)!.undelegatingSince), since);
  } finally { await st.crash(); }
  // a second restart after the alert: no second alert
  st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, arenaIds: [5], master, authority, cfg, walSync: false });
  try {
    await new Promise((r) => setTimeout(r, 2_500));
    assert.equal(st.bridge.alerts.filter((a) => a.what === "undelegation_stuck").length, 0, "alerted once (WAL undelegationAlerted)");
  } finally { await st.stop(); }
});

test("M6 (review): open_markets is held by the WAL (another match of the arena with econPending, no econDone), not only by a running loop", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false, cfg: { createHoldMs: 300 } });
  try {
    const prev = st.emu!.pdas.match(Buffer.alloc(16, 7)).toBase58();
    st.wal.match(prev, { arenaId: 5, state: "settled", econPending: true }); // its loop is not running (e.g. the bridge stopped)
    const opens = () => st.emu!.landedIx.filter((t) => !t.err && t.names.includes("econ:6")).length;
    const k = "create:m6-wal";
    const r = await new Client(st.url).req("POST", "/v1/matches", { agent_mask: 1 }, k);
    assert.notEqual(r.status, 200, "the create waits for the markets");
    await new Promise((res) => setTimeout(res, 3_000)); // the create goes on in the background
    assert.equal(opens(), 0, "no open_markets while the previous match's econ commits are not done");
    st.wal.match(prev, { econDone: true });
    const ok = await new Client(st.url).job("POST", "/v1/matches", { agent_mask: 1 }, k, 200);
    assert.equal(ok.status, 200, JSON.stringify(ok.body));
    assert.equal(opens(), 1);
  } finally { await st.stop(); }
});
