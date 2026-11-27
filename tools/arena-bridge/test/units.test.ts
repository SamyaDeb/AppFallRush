// Pure units: seat keys, the ladder / stuck verdict, error parsing and mapping, account layouts, PDAs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { PublicKey } from "@solana/web3.js";
import { readFileSync } from "node:fs";
import { SeatKeys } from "../src/seats.ts";
import { Ladder, BUDGETS } from "../src/ladder.ts";
import { errorName, parseTxErr, programError, CODE_OF } from "../src/errors.ts";
import { ARENA, WORLD, MATCH, INPUT, ringRec } from "../src/layout.ts";
import { ARENA_PROGRAM_ID, Pdas, ProgramIx, arenaKeys, commitment } from "../src/ix.ts";

const M = Buffer.alloc(32, 0x11), G = Buffer.alloc(32, 0x07), A = Buffer.alloc(32, 0x01), MA = Buffer.alloc(32, 0x02);

test("seat keys: deterministic per (genesis, program, arena, match, slot), distinct otherwise", () => {
  const k1 = new SeatKeys(Buffer.from(Array.from({ length: 32 }, (_, i) => i + 1)), G, ARENA_PROGRAM_ID.toBytes());
  const k2 = new SeatKeys(Buffer.from(Array.from({ length: 32 }, (_, i) => i + 1)), G, ARENA_PROGRAM_ID.toBytes());
  const keys = Array.from({ length: 12 }, (_, s) => k1.seat(A, MA, s).publicKey.toBase58());
  assert.deepEqual(keys, Array.from({ length: 12 }, (_, s) => k2.seat(A, MA, s).publicKey.toBase58()), "a restart re-derives the same keys");
  assert.equal(new Set(keys).size, 12);
  assert.notEqual(k1.seat(A, Buffer.alloc(32, 3), 0).publicKey.toBase58(), keys[0], "another match → another key");
  const otherCluster = new SeatKeys(Buffer.from(Array.from({ length: 32 }, (_, i) => i + 1)), Buffer.alloc(32, 8), ARENA_PROGRAM_ID.toBytes());
  assert.notEqual(otherCluster.seat(A, MA, 0).publicKey.toBase58(), keys[0], "another genesis hash → another key");
  // pinned vector (changing the derivation changes every seat of a running match: bump the domain instead)
  assert.deepEqual([keys[0], keys[11]], ["2ATqAe6cr63xRSoFYW8CWp3DSrvj2e8XhvxSDw38wobv", "B2Ysc6qmvNX9tLd9pKCFqeMktPjhvBxGF69qbS2fBpLX"]);
  assert.throws(() => new SeatKeys(M, G, ARENA_PROGRAM_ID.toBytes()), /degenerate/);
  assert.throws(() => new SeatKeys(Buffer.alloc(31, 1), G, ARENA_PROGRAM_ID.toBytes()), /32 bytes/);
  assert.equal(JSON.stringify(k1), '{"seatKeys":"[redacted]"}', "never serialized");
  assert.equal(k1.matchId("create:abc").toString("hex"), k2.matchId("create:abc").toString("hex"), "match id from the create key");
  assert.notEqual(k1.matchId("create:abc").toString("hex"), k1.matchId("create:abd").toString("hex"));
});

test("ladder: a landed CU-out steps down 6000 → 4500 → 2250 → 1000; progress resets; stuck only when every rung ran out", () => {
  const l = new Ladder("10:0", 2);
  assert.equal(l.budget(0), 6000);
  assert.ok(l.budget(5) < 6000 && l.budget(5) > 6000 - 64, "unique signatures from the budget, not the CU limit");
  assert.equal(l.landed(0, "10:0", false), null, "a crank that landed fine is no evidence");
  assert.equal(l.landed(0, "10:0", true), "down"); assert.equal(BUDGETS[l.level], 4500);
  assert.equal(l.landed(1, "10:0", true), "down"); assert.equal(BUDGETS[l.level], 2250);
  assert.equal(l.landed(2, "10:0", true), "down"); assert.equal(BUDGETS[l.level], 1000);
  assert.equal(l.landed(3, "10:0", true), null, "one 1000 CU-out is not yet the verdict (confirm 2)");
  assert.equal(l.landed(3, "9:0", true), null, "evidence about an older World state does not count");
  assert.equal(l.landed(3, "10:0", true), "stuck");
  // progress puts the ladder back on top and forgets the evidence
  const k = new Ladder("1:0", 1);
  k.landed(0, "1:0", true); k.landed(1, "1:0", true);
  assert.ok(k.progress("1:1")); assert.equal(k.level, 0);
  assert.equal(k.landed(3, "1:1", true), null, "1000 out alone (without the higher rungs at this key) is not stuck");
  // a slow ladder: cranks at 6000 still landing CU-out after the drop do not skip rungs
  const s = new Ladder("5:0", 1);
  assert.equal(s.landed(0, "5:0", true), "down");
  assert.equal(s.landed(0, "5:0", true), null, "a late 6000 result does not drop a second rung");
  assert.equal(BUDGETS[s.level], 4500);
});

test("tx errors: instruction index, custom code, CU exceeded, blockhash", () => {
  assert.deepEqual([parseTxErr({ InstructionError: [3, { Custom: 6103 }] }).index, parseTxErr({ InstructionError: [3, { Custom: 6103 }] }).custom], [3, 6103]);
  assert.ok(parseTxErr({ InstructionError: [1, "ComputationalBudgetExceeded"] }).cuExceeded);
  assert.ok(!parseTxErr({ InstructionError: [1, "InvalidAccountData"] }).cuExceeded);
  assert.ok(parseTxErr("BlockhashNotFound").blockhash);
  assert.equal(parseTxErr(null).index, null);
});

test("error mapping: 61xx and 60xx by name, WrongBeat carries expected", () => {
  assert.deepEqual(programError(6101, 7).body, { error: { code: 6101, name: "WrongBeat", expected: 7 } });
  assert.equal(programError(6103).status, 409);
  for (const [c, n] of [[6000, "Unauthorized"], [6027, "SessionInvalid"], [6006, "SlotNotAlive"], [6011, "InvalidChampion"], [6024, "AlreadyJoined"], [6025, "BadArenaState"], [6114, "BadDropQueue"], [6112, "MatchOver"]] as const) assert.equal(errorName(c), n);
  assert.equal(errorName(6999), "ProgramError6999");
  assert.equal(CODE_OF.CommitClosed, 6105);
  // the names match the committed IDL
  const idl = JSON.parse(readFileSync(new URL("../../../docs/arena/interfaces/fall_rush_arena.json", import.meta.url), "utf8"));
  for (const e of idl.errors) {
    const want = e.code >= 6100 ? e.name.split("_").map((w: string) => w[0].toUpperCase() + w.slice(1)).join("") : e.name;
    assert.equal(errorName(e.code), want, `code ${e.code}`);
  }
});

test("layouts: the offsets the gateway reads (rpc.rs off) and run-gated.ts", () => {
  assert.deepEqual([ARENA.LEN, ARENA.GATE_REACHED, ARENA.AGENT_MASK, ARENA.BEAT, ARENA.GATE_TICK, ARENA.DEADLINE_SLOT, ARENA.ELIG, ARENA.LIVE, ARENA.AUTO, ARENA.DROP_CUT, ARENA.CUR_INTENTS], [1624, 1433, 1434, 1436, 1440, 1448, 1460, 1462, 1464, 1466, 1468]);
  assert.deepEqual([WORLD.LEN, WORLD.CORE_VERSION, WORLD.BYTES, WORLD.TICK, WORLD.PART_PENDING, WORLD.PHASE, WORLD.ROUND_PHASE], [132, 142, 208, 128, 136, 138, 199]);
  assert.deepEqual([MATCH.STATUS, MATCH.VRF_SEED, MATCH.CHAMPION, MATCH.RECEIPT], [26, 170, 294, 295]);
  assert.equal(ARENA.OVER, 1560, "v1.2 over byte");
  const inp = Buffer.alloc(INPUT.LEN);
  const o = INPUT.RING + INPUT.REC * (13 % 8);
  inp.writeUInt32LE(13, o); inp.fill(7, o + 4, o + 36); inp[o + 36] = 14; inp[o + 37] = 0xff; inp[o + 38] = 2;
  assert.deepEqual({ ...ringRec(inp, 13)!, commit: undefined }, { beat: 13, commit: undefined, code: 14, arg: -1, state: 2 });
  assert.equal(ringRec(inp, 5), null, "beat 5 shares the ring index with 13 but is another beat");
});

test("PDAs and account lists: buffer PDA under the owner program (IDL), v1.2 seams", () => {
  const idl = JSON.parse(readFileSync(new URL("../../../docs/arena/interfaces/fall_rush_arena.json", import.meta.url), "utf8"));
  const dm = idl.instructions.find((i: any) => i.name === "delegate_match");
  const buf = dm.accounts.find((a: any) => a.name === "buffer_match_account");
  assert.equal(new PublicKey(Uint8Array.from(buf.pda.program.value)).toBase58(), ARENA_PROGRAM_ID.toBase58(), "the buffer PDA is derived under the Arena program");
  const p = new Pdas();
  const keys = arenaKeys(p, 5, Array.from({ length: 5 }, (_, i) => new PublicKey(Buffer.alloc(32, i + 1))));
  const m = p.match(Buffer.alloc(16, 1));
  const v11 = new ProgramIx(p, "1.1", false), v12 = new ProgramIx(p, "1.2", false);
  assert.equal(v11.advanceBeat(m, keys, 3).keys.length, 3 + 5 + 12);
  assert.equal(v12.advanceBeat(m, keys, 3).keys.length, 3 + 5 + 12 + 1, "v1.2: the DropQueue PDA");
  const ck = v11.crank(keys, m, 6000).keys;
  assert.deepEqual(ck.slice(0, 4).map((k) => k.isWritable), [true, true, true, true], "arena, world, event log, match writable (v1.2 P3)");
  assert.equal(ck[21].pubkey.toBase58(), keys.drops.toBase58(), "the DropQueue at index 21");
  assert.equal(v11.openLobby(m, keys, m).keys.filter((k) => k.isWritable).length, 1 + 12, "open_lobby passes all 12 InputBufs");
  assert.equal(v12.joinAgent(m, keys, 0, m, m, m).data.length, 8 + 1 + 32, "v1.2-P keeps join_agent(slot, wallet)");
  assert.equal(v12.joinAgent(m, keys, 0, m, m, m).keys.length, 5);
  const w3c = new ProgramIx(p);
  assert.ok(w3c.w3c && w3c.version === "1.2", "the final program (W3c, v1.2) is the default");
  assert.equal(w3c.joinAgent(m, keys, 0, m, m, m).data.length, 8 + 1 + 32 + 32, "W3c: + callsign");
  assert.equal(w3c.joinAgent(m, keys, 0, m, m, m).keys.length, 6, "W3c: + the Match account");
  assert.equal(v11.joinAgent(m, keys, 0, m, m, m).data.length, 8 + 1 + 32);
  assert.equal(v11.commitIntent(m, keys, 0, 1, Buffer.alloc(32)).keys[3].pubkey.toBase58(), ARENA_PROGRAM_ID.toBase58(), "no session token for agent seats");
  assert.equal(commitment(A, MA, 3, 9, 0, -1, Buffer.alloc(16)).length, 32);
});
