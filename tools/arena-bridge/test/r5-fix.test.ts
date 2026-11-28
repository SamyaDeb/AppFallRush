// The first real R5 gate run (docs/proof/a4/r5/20261128T022324Z-gate-full3-aca1f63): every dropq_topup failed Custom 1
// (W5 R-9: the ephemeral SPL token's rent pool unfunded on a fresh local chain), each finished match's econ step retried
// forever and the WAL hold kept the arena's next open_markets waiting: m3's create got 503 for 20+ min.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair } from "@solana/web3.js";
import { randomBytes } from "node:crypto";
import { startEmulated } from "../src/app.ts";
import { Emulator } from "../src/emulator/chain.ts";
import { DQ, rentExempt } from "../src/markets.ts";
import { Client, TOKEN, tmp } from "./helpers.ts";

const fast = { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 };
async function until(f: () => boolean, ms = 30_000, what = "condition") {
  const t0 = Date.now();
  while (!f()) { if (Date.now() - t0 > ms) throw new Error(`timeout: ${what}`); await new Promise((r) => setTimeout(r, 25)); }
}

test("R-9: a DropQueue top-up that keeps failing is skipped after topupAttempts with one ALERT_dropq_topup_failed; the econ commits complete", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], version: "1.2", walSync: false, cfg: { topupAttempts: 3 } });
  try {
    const emu = st.emu!;
    emu.faults.failIx.set("topup", { n: 1_000_000, code: 1 }); // system: insufficient funds (the rent pool)
    emu.lamports.set(emu.pdas.drops(emu.pdas.arena(5)).toBase58(), rentExempt(DQ.LEN)); // a short runway: a top-up is due
    emu.lamports.set(st.bridge.d.baseLane.payer.publicKey.toBase58(), 10_000_000_000);
    const c = new Client(st.url);
    const { match: m } = (await c.create({ agent_mask: 1 })).body;
    assert.equal((await c.job("POST", `/v1/matches/${m}/abort`, { reason: "t" }, `abort:${m}`)).status, 200);
    await until(() => !!st.wal.matches.get(m)?.econDone, 30_000, "econDone despite the failing top-up");
    assert.equal(st.bridge.alerts.filter((a) => a.what === "dropq_topup_failed" && a.m === m).length, 1, "alerted once");
    assert.equal(emu.econ.commits.size, 6, "the 5 Markets + DropQueue committed");
    assert.equal(emu.landedIx.filter((t) => t.err && t.names.includes("topup")).length, 3, "three attempts, then skipped");
    assert.equal(st.wal.matches.get(m)!.topupSkipped, true);
    // the arena's next match opens its markets
    assert.equal((await c.create({ agent_mask: 1 })).status, 200);
  } finally { await st.stop(); }
});

test("R-9 set-up: the top-up's rent pool is the ephemeral SPL token's [\"rent\"] PDA 4RvdEG…; set-up refuses to start matches without it funded", async () => {
  const { RENT_POOL, PAYER_MIN, RENT_POOL_MIN, topupPrereqFailures } = await import("../r5/prereqs.ts");
  const { lamportsDelegatedTransferIx } = await import("../src/markets.ts");
  assert.equal(RENT_POOL.toBase58(), "4RvdEGaUyChj3AketeBZoY1EotNtPveMFUXL8DVetrAp", "W5 R-9's account");
  const ix = lamportsDelegatedTransferIx(Keypair.generate().publicKey, Keypair.generate().publicKey, 1n);
  assert.ok(ix.keys[1].pubkey.equals(RENT_POOL) && ix.keys[1].isWritable, "the pool the top-up draws on");
  const ok = { rentPool: RENT_POOL_MIN, splProgram: { executable: true }, payers: { p: PAYER_MIN } };
  assert.deepEqual(topupPrereqFailures(ok), []);
  assert.match(topupPrereqFailures({ ...ok, rentPool: null }).join(), /rent pool 4RvdEG/, "a fresh chain: no pool account");
  assert.match(topupPrereqFailures({ ...ok, splProgram: null }).join(), /SPLxh1/);
  assert.match(topupPrereqFailures({ ...ok, payers: { p: 1 } }).join(), /payer p/);
});

async function restartWith(rec: Record<string, unknown>, setup?: (emu: Emulator) => void, cfg: Record<string, unknown> = {}) {
  const dir = tmp(), authority = Keypair.generate(), master = randomBytes(32);
  const emu = new Emulator({ authority: authority.publicKey, version: "1.2", ...fast });
  emu.setupArena(5);
  setup?.(emu);
  let st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, authority, master, arenaIds: [5], version: "1.2", walSync: false });
  const prev = emu.pdas.match(Buffer.alloc(16, 0x42)).toBase58(); // no such Match on this chain
  st.wal.match(prev, { key: "create:old", arenaId: 5, matchId: Buffer.alloc(16, 0x42).toString("hex"), agentMask: 1, windowMs: 10_000, state: "settled", econPending: true, ...rec });
  await st.stop();
  st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, authority, master, arenaIds: [5], version: "1.2", walSync: false, cfg });
  return { st, emu, prev };
}
const opens = (emu: Emulator) => emu.landedIx.filter((t) => !t.err && t.names.includes("econ:6")).length;

test("econ hold: a WAL record of another chain (genesis) is not resumed and does not hold the arena's open_markets", async () => {
  const { st, emu, prev } = await restartWith({ genesis: "1111111111111111111111111111111111111111111" });
  try {
    assert.ok(st.bridge.alerts.some((a) => a.what === "wal_other_chain" && a.m === prev));
    assert.equal(st.wal.matches.get(prev)!.abandoned, "other_chain");
    const r = await new Client(st.url).job("POST", "/v1/matches", { agent_mask: 1 }, "create:new", 200);
    assert.equal(r.status, 200, JSON.stringify(r.body));
    assert.equal(opens(emu), 1, "the new match's markets opened");
    const cur = st.wal.matches.get(r.body.match)!;
    assert.equal(typeof cur.genesis, "string", "new records carry this chain's genesis");
  } finally { await st.stop(); }
});

test("econ hold: a legacy record (no genesis) whose Match exists nowhere is abandoned with one alert, not waited for forever", async () => {
  const { st, emu, prev } = await restartWith({}, (e) => e.faults.failIx.set("p6:16", { n: 1_000_000, code: 6005 }));
  try {
    await until(() => !!st.wal.matches.get(prev)?.econAbandoned, 20_000, "abandoned");
    assert.equal(st.bridge.alerts.filter((a) => a.what === "econ_abandoned" && a.m === prev).length, 1);
    emu.faults.failIx.delete("p6:16");
    const r = await new Client(st.url).job("POST", "/v1/matches", { agent_mask: 1 }, "create:new2", 200);
    assert.equal(r.status, 200, JSON.stringify(r.body));
    assert.equal(opens(emu), 1);
  } finally { await st.stop(); }
});

test("R5 state: the bridge / gateway state dirs are this run's own (fresh per run, the same across its restarts)", async () => {
  const { runStateDirs } = await import("../r5/statedir.ts");
  const st = "/home/u/.local/state/fall-rush/arena-r5";
  const a = runStateDirs(st, "/repo/docs/proof/a4/r5/20261128T022324Z-gate-full3-aca1f63");
  assert.equal(a.bridgeData, `${st}/runs/20261128T022324Z-gate-full3-aca1f63/bridge-data`);
  assert.equal(a.gatewayState, `${st}/runs/20261128T022324Z-gate-full3-aca1f63/gw-state`);
  assert.notEqual(a.bridgeData, `${st}/bridge-data`, "never the shared dir earlier runs used");
  assert.deepEqual(runStateDirs(st, "/repo/docs/proof/a4/r5/20261128T022324Z-gate-full3-aca1f63/"), a, "the same run → the same dirs (kill / restart)");
  assert.notEqual(runStateDirs(st, "/repo/docs/proof/a4/r5/20261128T030000Z-gate-full3-aca1f63").bridgeData, a.bridgeData, "another run → another dir");
  assert.equal(runStateDirs(st, "/x/run", "/tmp/r").bridgeData, "/tmp/r/bridge-data", "R5_RUN_STATE (a4-r5.sh) wins");
  assert.throws(() => runStateDirs(st, ""));
});

test("econ hold: one transient null read of the Match on both chains does not abandon (a second confirmed read must agree)", async () => {
  const prevKey = new Emulator({ authority: Keypair.generate().publicKey }).pdas.match(Buffer.alloc(16, 0x42)).toBase58();
  let reads = 0;
  const { st } = await restartWith({}, (e) => {
    e.faults.failIx.set("p6:16", { n: 1_000_000, code: 6005 });
    const h = (e as any).handle.bind(e);
    (e as any).handle = (method: string, p: any[]) => {
      if (method === "getMultipleAccounts" && p[0]?.length === 1 && p[0][0] === prevKey && ++reads > 2) {
        // after the first null round the Match "appears" (the null was a lagging node)
        return { context: { slot: 1 }, value: [{ data: ["", "base64"], owner: "11111111111111111111111111111111", lamports: 1, executable: false, rentEpoch: 0 }] };
      }
      return h(method, p);
    };
  }, { econAbandonConfirmMs: 200 });
  try {
    await until(() => reads >= 3, 20_000, "the confirming read");
    await new Promise((r) => setTimeout(r, 1_500));
    const prev = [...st.wal.matches.values()].find((r) => r.m === prevKey)!;
    assert.ok(!prev.econAbandoned, "not abandoned on one null round");
    assert.ok(!st.bridge.alerts.some((a) => a.what === "econ_abandoned"));
  } finally { await st.stop(); }
});

test("R-9: a top-up failing with transport errors does not count toward topupFails; a skipped top-up still raises ALERT_dropq_runway", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], version: "1.2", walSync: false, cfg: { topupAttempts: 2 } });
  try {
    const emu = st.emu!, c = new Client(st.url);
    emu.lamports.set(emu.pdas.drops(emu.pdas.arena(5)).toBase58(), rentExempt(DQ.LEN)); // short runway: top-up due
    emu.lamports.set(st.bridge.d.baseLane.payer.publicKey.toBase58(), 10_000_000_000);
    // transport trouble on the top-up's lane: the base lane's sends fail (not a program result)
    const lane = st.bridge.d.baseLane, exec = lane.exec.bind(lane);
    let transportFails = 3;
    lane.exec = (ixs, ...rest) => (transportFails > 0 && ixs.some((x) => x.programId.toBase58().startsWith("SPLxh1")) ? (transportFails--, Promise.resolve({ ok: false, sig: "", err: { Transport: "timeout" }, preflight: false } as any)) : exec(ixs, ...rest));
    emu.faults.failIx.set("topup", { n: 1_000_000, code: 1 });
    const { match: m } = (await c.create({ agent_mask: 1 })).body;
    assert.equal((await c.job("POST", `/v1/matches/${m}/abort`, { reason: "t" }, `abort:${m}`)).status, 200);
    await until(() => !!st.wal.matches.get(m)?.econDone, 40_000, "econDone");
    assert.equal(transportFails, 0, "the transport failures happened");
    assert.equal(st.wal.matches.get(m)!.topupFails, 2, "only the two program failures (Custom 1) counted");
    assert.ok(st.bridge.alerts.some((a) => a.what === "dropq_runway" && a.m === m), "the runway alert after the skip");
  } finally { await st.stop(); }
});
