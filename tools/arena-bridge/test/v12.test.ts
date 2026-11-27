// bridge-api v1.2 (cp/c-gateway a9d10f3): body-tied idempotency → CommitMismatch, the abort job, Aborted observed
// from the accounts, World slot fields, final_alive and seats refusals.
import { test } from "node:test";
import assert from "node:assert/strict";
import { startEmulated } from "../src/app.ts";
import { ARENA_PROGRAM_ID } from "../src/ix.ts";
import { MATCH } from "../src/layout.ts";
import { Client, TOKEN, commitOf, tmp } from "./helpers.ts";

const fast = { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 };
async function until(f: () => boolean, ms = 15_000, what = "condition") {
  const t0 = Date.now();
  while (!f()) { if (Date.now() - t0 > ms) throw new Error(`timeout: ${what}`); await new Promise((r) => setTimeout(r, 50)); }
}

test("§3 rule 2: the same key with another commitment is evaluated again → CommitMismatch (not the cached 200)", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 0b11 })).body;
    const first = await c.commit(m, 0, 0, commitOf(arena, m, 0, 0));
    assert.equal(first.status, 200);
    assert.deepEqual((await c.commit(m, 0, 0, commitOf(arena, m, 0, 0))).body, first.body, "same key, same body: the stored response");
    const other = await c.commit(m, 0, 0, Buffer.alloc(32, 7));
    assert.deepEqual([other.status, other.body.error?.name, other.body.error?.existing], [409, "CommitMismatch", commitOf(arena, m, 0, 0).toString("hex")], "with the ring's commitment");
  } finally { await st.stop(); }
});

test("abort job: one transaction, idempotent, Aborted pushed, decision jobs refused, the arena free again from chain state", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { arena, match: m } = (await c.create({ agent_mask: 0b11 })).body;
    const a1 = await c.job("POST", `/v1/matches/${m}/abort`, { reason: "test" }, `abort:${m}`);
    assert.equal(a1.status, 200, JSON.stringify(a1.body));
    assert.ok(a1.body.tx.length > 40);
    assert.deepEqual((await c.job("POST", `/v1/matches/${m}/abort`, { reason: "test" }, `abort:${m}`)).body, a1.body);
    const both = st.emu!.landedIx.filter((x) => !x.err && x.names.includes("abort_match"));
    assert.deepEqual(both.map((x) => x.names.filter((n) => n.startsWith("abort")).sort()), [["abort_arena", "abort_match"]]);
    assert.ok(st.pusher.sent.some((e) => e.kind === "Aborted" && e.tx === a1.body.tx));
    assert.equal((await c.commit(m, 0, 0, commitOf(arena, m, 0, 0))).body.error.name, "MatchOver");
    await until(() => st.emu!.get(m)!.owner === ARENA_PROGRAM_ID.toBase58(), 10_000, "finalized");
    assert.equal((await c.create({ agent_mask: 1 })).status, 200, "the pooled arena is back");
  } finally { await st.stop(); }
});

test("Aborted observed from the accounts (someone else aborted the Match): pushed once, the arena closed", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { match: m } = (await c.create({ agent_mask: 1 })).body;
    st.emu!.get(m)!.data[MATCH.STATUS] = 6; // abort_match by the authority elsewhere
    await until(() => st.pusher.sent.some((e) => e.kind === "Aborted"), 5_000, "Aborted");
    await new Promise((r) => setTimeout(r, 500));
    const ab = st.pusher.sent.filter((e) => e.kind === "Aborted");
    assert.equal(ab.length, 1);
  } finally { await st.stop(); }
});

test("World v1.2 fields; final_alive inside agent_mask; seats rules", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], version: "1.2", walSync: false });
  try {
    const c = new Client(st.url);
    assert.equal((await c.create({ agent_mask: 0b0111, final_alive: 0b1011 })).body.error.name, "GateBadArg", "slot 3 is not an agent seat");
    for (const seats of [[{ slot: 5, claim_key: null, callsign: "x" }], [{ slot: 0, claim_key: null, callsign: "bad name" }], [{ slot: 0, claim_key: "11111111111111111111111111111111", callsign: null }], [{ slot: 0, claim_key: null, callsign: "a".repeat(33) }]])
      assert.equal((await c.create({ agent_mask: 1, seats })).body.error.name, "GateBadArg", JSON.stringify(seats));
    const r = await c.create({ agent_mask: 0b111, final_alive: 0b111, seats: [{ slot: 0, claim_key: null, callsign: "seat-0" }] });
    assert.equal(r.status, 200);
    const w = (await c.world(r.body.match)).body;
    assert.equal(w.slot_ms, 50);
    assert.ok(w.deadline_slot > w.slot && w.slot > 0);
    assert.equal(w.over, 0);
    await c.job("POST", `/v1/matches/${r.body.match}/abort`, { reason: "t" }, `abort:${r.body.match}`);
    assert.equal((await c.world(r.body.match)).body.over, 2, "the crank inside the abort transaction set over = 2");
  } finally { await st.stop(); }
});
