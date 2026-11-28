// A12 (r5/arena-realtime.ts): an arena back to realtime after a gated match. The plan per arena state, idempotence,
// and the transaction's instruction bytes / account order (the same ones the LiteSVM test
// crates/rush-core-sbf-check/tests/gated.rs `a12_arena_back_to_realtime_after_a_gated_match` lands on the real .so).
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey } from "@solana/web3.js";
import { ARENA, ARENA_STATUS, N, decodeArena } from "../src/layout.ts";
import { Pdas, disc } from "../src/ix.ts";
import { isRealtime, keepWindowMs, planIxs, planRealtime, redact } from "../r5/arena-realtime.ts";

const P = new Pdas();
const OLD_MATCH = new PublicKey("2ttmVkThmYL58qwzh9Ym9S3EY9tWTtL8DacSjzosZDxC");

/** An Arena account: by default the devnet arena 1 state of 2026-11-29 (after an agent match: DONE, gated, 12 agents). */
function arenaBytes(o: { status?: number; gate?: number; agents?: number; window?: number; slotMs?: number } = {}) {
  const b = Buffer.alloc(ARENA.LEN);
  OLD_MATCH.toBuffer().copy(b, ARENA.MATCH_ACCOUNT);
  b[ARENA.ID] = 1;
  b[ARENA.STATUS] = o.status ?? ARENA_STATUS.DONE;
  b[ARENA.SLOT_MS] = o.slotMs ?? 10;
  b[ARENA.GATE_MODE] = o.gate ?? 1;
  b.writeUInt16LE(o.agents ?? 0xfff, ARENA.AGENT_MASK);
  b.writeUInt32LE(o.window ?? 1000, ARENA.WINDOW_SLOTS);
  b[ARENA.OVER] = 1;
  return b;
}

test("A12 plan: gated DONE with agents → one tx [open_lobby(own match), set_gate(0, same window), end_sim]", () => {
  const a = decodeArena(arenaBytes());
  const p = planRealtime(a);
  assert.equal(p.kind, "send");
  assert.deepEqual(p.steps, ["open_lobby", "set_gate", "end_sim"]);
  assert.equal(p.match, OLD_MATCH.toBase58(), "the match pointer stays");
  assert.equal(p.windowMs, 10_000, "1000 slots × 10 ms: set_gate gives window_slots 1000 back");
  assert.equal(isRealtime(a), false);
  // ABORTED / IDLE after a gated run: the same three steps
  for (const status of [ARENA_STATUS.ABORTED, ARENA_STATUS.IDLE]) assert.deepEqual(planRealtime(decodeArena(arenaBytes({ status }))).steps, ["open_lobby", "set_gate", "end_sim"]);
});

test("A12 plan: fewest steps, idempotent, refuses what belongs to a running owner", () => {
  assert.deepEqual(planRealtime(decodeArena(arenaBytes({ agents: 0 }))).steps, ["set_gate"], "gated, no agents: set_gate alone");
  for (const status of [ARENA_STATUS.DONE, ARENA_STATUS.LOBBY, ARENA_STATUS.IDLE, ARENA_STATUS.ABORTED]) {
    const a = decodeArena(arenaBytes({ status, gate: 0, agents: 0 }));
    assert.equal(planRealtime(a).kind, "noop", `already realtime (${status})`);
    assert.equal(isRealtime(a), true);
  }
  assert.equal(planRealtime(decodeArena(arenaBytes({ status: ARENA_STATUS.RUNNING }))).kind, "refuse");
  assert.equal(planRealtime(decodeArena(arenaBytes({ status: ARENA_STATUS.RUNNING, gate: 0, agents: 0 }))).kind, "refuse");
  assert.equal(planRealtime(decodeArena(arenaBytes({ status: ARENA_STATUS.LOBBY }))).kind, "refuse", "a gated lobby being set up");
  assert.equal(keepWindowMs({ windowSlots: 0, slotMs: 10 }), 0, "never gated: the program default");
});

test("A12 instructions: bytes and account order (bridge builders = gated.rs realtime_ixs)", () => {
  const auth = Keypair.generate().publicKey;
  const a = decodeArena(arenaBytes());
  const [open, gate, end] = planIxs(planRealtime(a), auth, 1, a);
  const arena = P.arena(1), world = P.world(arena);
  assert.ok(open.data.equals(Buffer.concat([disc("open_lobby"), OLD_MATCH.toBuffer()])));
  assert.deepEqual(open.keys.map((k) => [k.pubkey.toBase58(), k.isSigner, k.isWritable]), [
    [auth.toBase58(), true, false], [arena.toBase58(), false, true], [world.toBase58(), false, false],
    ...Array.from({ length: N }, (_, s) => [P.input(arena, s).toBase58(), false, true]),
  ]);
  const w = Buffer.alloc(4); w.writeUInt32LE(10_000);
  assert.ok(gate.data.equals(Buffer.concat([disc("set_gate"), Buffer.from([0]), w])));
  assert.deepEqual(gate.keys.map((k) => [k.pubkey.toBase58(), k.isSigner, k.isWritable]), [[auth.toBase58(), true, false], [arena.toBase58(), false, true]]);
  assert.ok(end.data.equals(disc("end_sim")));
  assert.deepEqual(end.keys.map((k) => [k.pubkey.toBase58(), k.isSigner, k.isWritable]), [[auth.toBase58(), true, false], [arena.toBase58(), false, true], [world.toBase58(), false, false]]);
  assert.equal(arena.toBase58(), "5Daz2fAAWDhPSMiYYVuQwDVLhRocYtejPAuai2uxrNeY", "devnet arena 1 PDA");
});

test("A12 output: an RPC api-key never prints", () => {
  assert.equal(redact("https://devnet.helius-rpc.com/?api-key=abc-123 x"), "https://devnet.helius-rpc.com/?api-key=REDACTED x");
});
