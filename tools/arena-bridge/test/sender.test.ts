// Lanes over the emulator: blockhash refresh by slot age (not a timer), re-signing when a blockhash dies, preflight
// errors with the instruction index, 429 / timeout backoff that never becomes a program result.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair } from "@solana/web3.js";
import { Emulator } from "../src/emulator/chain.ts";
import { Rpc, RpcError, withRetry } from "../src/rpc.ts";
import { Lane, SlotClock } from "../src/sender.ts";
import { ARENA_PROGRAM_ID, Pdas, ProgramIx, arenaKeys } from "../src/ix.ts";
import { decodeArena } from "../src/layout.ts";
import { PublicKey } from "@solana/web3.js";

function setup() {
  const auth = Keypair.generate();
  const emu = new Emulator({ authority: auth.publicKey, slotMs: 1_000_000 }); // the slot moves only by slotOffset
  emu.setupArena(5);
  const rpc = new Rpc(emu.transport());
  const lane = new Lane("decide", rpc, auth, new SlotClock(), { confirmPollMs: 5, resendMs: 20, maxAgeSlots: 60, deadAgeSlots: 140 });
  const p = new Pdas(ARENA_PROGRAM_ID), pix = new ProgramIx(p);
  const a = decodeArena(emu.get(p.arena(5))!.data);
  const keys = arenaKeys(p, 5, a.maps.map((k) => new PublicKey(k)));
  return { emu, rpc, lane, auth, pix, keys };
}

test("blockhash: refreshed when it is maxAgeSlots behind the slot clock, never per send", async () => {
  const { emu, rpc, lane } = setup();
  await lane.blockhash();
  for (let i = 0; i < 20; i++) await lane.blockhash();
  assert.equal(rpc.counts.get("getLatestBlockhash"), 1, "20 sends in one slot window: one fetch");
  emu.slotOffset += 59; await rpc.getSlot(); await lane.blockhash();
  assert.equal(rpc.counts.get("getLatestBlockhash"), 1, "59 slots old: still used");
  emu.slotOffset += 1; await rpc.getSlot(); await lane.blockhash();
  assert.equal(rpc.counts.get("getLatestBlockhash"), 2, "60 slots old: refreshed");
});

test("exec: a transaction that never lands is re-signed once its blockhash is dead; a preflight error names the instruction", async () => {
  const { emu, lane, auth, pix, keys } = setup();
  emu.faults.dropSends = 1;
  const sigs: string[] = [];
  const p = lane.exec([pix.setGate(auth.publicKey, keys, 1, 10_000)], [auth], (s) => sigs.push(s));
  await new Promise((r) => setTimeout(r, 60));
  emu.slotOffset += 145; // the first blockhash is dead
  const o = await p;
  assert.ok(o.ok, JSON.stringify(o));
  assert.equal(sigs.length, 2, "re-signed once");
  assert.equal(lane.resigned, 1);
  // preflight: the second instruction is refused (GateBadArg 6113: mode 2) → index 1, nothing landed
  const bad = await lane.exec([pix.setGate(auth.publicKey, keys, 1, 10_000), pix.setGate(auth.publicKey, keys, 2, 0)], [auth], () => {}, { preflight: true });
  assert.ok(!bad.ok && bad.preflight);
  assert.deepEqual((bad as any).err, { InstructionError: [1, { Custom: 6113 }] });
});

test("RPC trouble is transport, retried with backoff (429, timeouts), never a program result", async () => {
  const { emu, rpc, lane, auth, pix, keys } = setup();
  emu.faults.rate429 = 3;
  const t0 = Date.now();
  const s = await withRetry(() => rpc.getSlot(), { baseMs: 10 });
  assert.ok(s > 0 && Date.now() - t0 >= 30, "backed off");
  emu.faults.timeouts = 2;
  await assert.rejects(withRetry(() => rpc.getSlot(), { tries: 2, baseMs: 1 }), (e) => e instanceof RpcError && e.transient);
  emu.faults.rate429 = 6;
  const o = await lane.exec([pix.setGate(auth.publicKey, keys, 1, 10_000)], [auth], () => {});
  assert.ok(o.ok, "a send through a burst of 429s lands");
});
