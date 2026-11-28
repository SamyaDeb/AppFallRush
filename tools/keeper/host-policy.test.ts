// A12 lobby host: unit tests for the demand, cap, balance and guard decisions (no RPC, no keys).
//   node --experimental-strip-types --no-warnings --test tools/keeper/host-policy.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import * as H from "./host-policy.ts";

const T0 = Date.parse("2026-11-29T10:00:00Z");
const C = H.DEFAULTS;
const snap = (o: Partial<H.Snapshot> = {}): H.Snapshot => ({
  busy: false, waiting: 1, demandPolls: 2, arenaStatus: H.STATUS.done, gateMode: 0, balanceLamports: 145_000_000,
  state: H.today(null, T0), backoffUntil: 0, now: T0, ...o,
});

test("demand: no phone waiting → no match (idle, quiet); a waiting phone → open with that many humans", () => {
  assert.deepEqual(H.decide(snap({ waiting: 0 }), C), { open: false, reason: "idle: no phone waiting", quiet: true });
  assert.deepEqual(H.decide(snap({ waiting: 1 }), C), { open: true, humans: 1, reason: "open" });
  assert.deepEqual(H.decide(snap({ waiting: 3 }), C), { open: true, humans: 3, reason: "open" });
  assert.equal((H.decide(snap({ waiting: 40 }), C) as any).humans, 12, "never more humans than seats");
});

test("demand: unreadable relay is no demand; the demand must hold for HOST_DEMAND_POLLS polls", () => {
  assert.equal(H.decide(snap({ waiting: null }), C).open, false);
  assert.match(H.decide(snap({ waiting: null }), C).reason, /unreadable/);
  assert.equal(H.decide(snap({ demandPolls: 1 }), C).open, false);
  assert.equal(H.decide(snap({ demandPolls: 2 }), C).open, true);
  assert.equal(H.demandOf({ waitingLobby: 2 }), 2);
  assert.equal(H.demandOf({ waitingLobby: 0 }), 0);
  assert.equal(H.demandOf({ clients: 3 }), null, "an old relay without the field is no demand");
  assert.equal(H.demandOf({ waitingLobby: -1 }), null);
  assert.equal(H.demandOf({ waitingLobby: "1" }), null);
  assert.equal(H.demandOf(null), null);
});

test("caps: one match at a time; the daily cap counts attempts per UTC day and resets the next day", () => {
  assert.equal(H.decide(snap({ busy: true }), C).open, false);
  const full = { ...H.today(null, T0), opened: 6 };
  const d = H.decide(snap({ state: full }), C);
  assert.equal(d.open, false);
  assert.match(d.reason, /daily cap reached \(6\/6 on 2026-11-29 UTC\)/);
  assert.equal(H.decide(snap({ state: { ...full, opened: 5 } }), C).open, true);
  // the next UTC day: the counters start over
  const next = H.today(full, Date.parse("2026-11-30T00:00:01Z"));
  assert.deepEqual([next.day, next.opened, next.failStreak], ["2026-11-30", 0, 0]);
  assert.equal(H.today(full, Date.parse("2026-11-29T23:59:59Z")).opened, 6, "same day keeps the count");
  assert.equal(H.decide(snap({ state: { ...full, opened: 0 } }), { ...C, dailyCap: 0 }).open, false, "cap 0 = never");
});

test("balance: refuses below the minimum (0.03 SOL default) and when the balance is unknown", () => {
  const low = H.decide(snap({ balanceLamports: 29_999_999 }), C);
  assert.equal(low.open, false);
  assert.match(low.reason, /low balance: 0\.0300 SOL < 0\.0300 SOL/);
  assert.equal(H.decide(snap({ balanceLamports: 30_000_000 }), C).open, true);
  assert.equal(H.decide(snap({ balanceLamports: null }), C).open, false);
  // the user's devnet budget: 0.145 SOL at ~0.015 per match → the cap and the floor both bound the spend
  let bal = 145_000_000, st = H.today(null, T0), n = 0;
  for (;;) {
    const d = H.decide(snap({ balanceLamports: bal, state: st }), C);
    if (!d.open) break;
    st = { ...st, opened: st.opened + 1 }; bal -= 15_000_000; n++;
  }
  assert.equal(n, 6, "six matches a day at most");
  assert.ok(bal >= 30_000_000);
});

test("arena: never a gated arena, never over a lobby or a running match; IDLE / DONE / ABORTED are hostable", () => {
  assert.match(H.decide(snap({ gateMode: 1 }), C).reason, /gated/);
  assert.match(H.decide(snap({ arenaStatus: H.STATUS.lobby }), C).reason, /busy \(status 1\)/);
  assert.match(H.decide(snap({ arenaStatus: H.STATUS.running }), C).reason, /busy \(status 2\)/);
  assert.equal(H.decide(snap({ arenaStatus: null }), C).open, false);
  for (const s of [H.STATUS.idle, H.STATUS.done, H.STATUS.aborted]) assert.equal(H.decide(snap({ arenaStatus: s }), C).open, true);
  const d = new Uint8Array(1624); d[1409] = 3; d[1432] = 1;
  assert.deepEqual(H.arenaView(d), { status: 3, gate: 1 });
  assert.deepEqual(H.arenaView(null), { status: null, gate: null });
});

test("failures: a failed match backs off; HOST_MAX_FAILS in a row stops opening until the next day", () => {
  let st = { ...H.today(null, T0), opened: 1 };
  let r = H.afterMatch(st, false, 5_000_000, T0, C);
  assert.equal(r.state.failStreak, 1);
  assert.equal(r.backoffUntil, T0 + 120_000);
  assert.equal(H.decide(snap({ state: r.state, backoffUntil: r.backoffUntil, now: T0 + 1000 }), C).open, false);
  assert.equal(H.decide(snap({ state: r.state, backoffUntil: r.backoffUntil, now: T0 + 121_000 }), C).open, true);
  r = H.afterMatch(H.afterMatch(r.state, false, null, T0, C).state, false, null, T0, C);
  assert.equal(r.state.failStreak, 3);
  assert.match(H.decide(snap({ state: r.state, now: T0 + 10 * 60_000 }), C).reason, /stopped: 3 failed/);
  assert.equal(H.today(r.state, Date.parse("2026-11-30T08:00:00Z")).failStreak, 0);
  assert.equal(H.afterMatch(r.state, true, 15_000_000, T0, C).state.failStreak, 0, "a good match clears the streak");
});

test("guard: devnet arena 1 only, the Arena program only, no mainnet RPC", () => {
  const ok = { net: "devnet", arena: 1, programId: H.ARENA_PROGRAM };
  assert.equal(H.guardTarget(ok), null);
  assert.match(H.guardTarget({ ...ok, arena: 2 })!, /arena 1 only/);
  assert.match(H.guardTarget({ ...ok, arena: 3 })!, /arena 1 only/);
  assert.match(H.guardTarget({ ...ok, programId: "11111111111111111111111111111111" })!, /not the Arena program/);
  assert.match(H.guardTarget({ ...ok, rpcUrl: "https://mainnet.helius-rpc.com/?api-key=x" })!, /mainnet/);
  assert.match(H.guardTarget({ ...ok, net: "mainnet" })!, /local or devnet/);
  assert.equal(H.guardTarget({ ...ok, net: "local", arena: 0 }), null);
});

test("env config: defaults (cap 6, floor 0.03 SOL), overrides, nonsense refused", () => {
  assert.deepEqual(H.cfgFromEnv({}), C);
  assert.deepEqual(H.cfgFromEnv({ HOST_DAILY_CAP: "", HOST_MIN_BALANCE_SOL: "" }), C, "empty = default");
  const c = H.cfgFromEnv({ HOST_DAILY_CAP: "2", HOST_MIN_BALANCE_SOL: "0.05" }) as H.HostCfg;
  assert.deepEqual([c.dailyCap, c.minLamports], [2, 50_000_000]);
  assert.equal(typeof H.cfgFromEnv({ HOST_DAILY_CAP: "-1" }), "string");
  assert.equal(typeof H.cfgFromEnv({ HOST_DAILY_CAP: "x" }), "string");
  assert.equal(typeof H.cfgFromEnv({ HOST_MIN_BALANCE_SOL: "0" }), "string", "no floor below 0.01 SOL");
});

test("logs: api-key values and the RPC URL itself are redacted", () => {
  const url = "https://devnet.helius-rpc.com/?api-key=0123456789abcdef";
  assert.equal(H.redact(`FetchError: request to ${url} failed`, [url]), "FetchError: request to <rpc> failed");
  assert.equal(H.redact(`x ${url}&y=1 "api_key=zzz"`), 'x https://devnet.helius-rpc.com/?api-key=REDACTED&y=1 "api_key=REDACTED"');
  assert.equal(H.redact("plain line"), "plain line");
});

test("prune: keeps the newest run folders", () => {
  assert.deepEqual(H.pruneList(["host-3", "host-1", "host-2"], 2), ["host-1"]);
  assert.deepEqual(H.pruneList(["a"], 5), []);
});
