// FIN-01 claim script (tools/arena-bridge/r5/claim.ts): builds vault.rs claim_crown exactly (message, Ed25519
// precompile, accounts), checked against a match the emulator settled with one house claim key on every house seat.
// The emulator does not model claim_crown itself: byte-level against the program's layout (vault.rs, lib.rs ClaimCrown).
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey, SYSVAR_INSTRUCTIONS_PUBKEY, SystemProgram } from "@solana/web3.js";
import { createPublicKey, verify } from "node:crypto";
import { startEmulated } from "../src/app.ts";
import { ARENA_PROGRAM_ID, disc } from "../src/ix.ts";
import { MATCH, XFLAG } from "../src/layout.ts";
import { CLAIM_DOMAIN, MPL_CORE, claimCrownOnChain, claimIxs, claimMessage, claimable, isLocalRpc } from "../r5/claim.ts";
import { Rpc } from "../src/rpc.ts";
import { Client, TOKEN, commitOf, salt, tmp } from "./helpers.ts";

test("FIN-01 claim script: claim_message, the Ed25519 instruction and claim_crown match vault.rs (on an emulator-settled house Crown)", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 }, arenaIds: [5], walSync: false });
  try {
    const claim = Keypair.generate();
    const c = new Client(st.url);
    const cr = await c.create({ agent_mask: 0b1110, final_alive: 0b1110, seats: [1, 2, 3].map((slot) => ({ slot, claim_key: claim.publicKey.toBase58(), callsign: `house-${slot}` })) });
    assert.equal(cr.status, 200, JSON.stringify(cr.body));
    const { arena, match: m } = cr.body;
    let w = (await c.world(m)).body;
    for (let b = 0; w.phase < 11; b++) {
      await Promise.all([1, 2, 3].map((s) => c.commit(m, b, s, commitOf(arena, m, s, b))));
      await Promise.all([1, 2, 3].map((s) => c.reveal(m, b, s, 0, -1, salt(m, s, b))));
      await c.advance(m, b);
      w = await c.awaitGate(m, b);
    }
    const t0 = Date.now();
    while (!st.pusher.sent.some((e) => e.kind === "Settled")) { if (Date.now() - t0 > 30_000) throw new Error("timeout: Settled"); await new Promise((r) => setTimeout(r, 25)); }
    const d = Buffer.from(st.emu!.get(m)!.data);
    const champ = d[MATCH.CHAMPION];
    assert.ok(d[MATCH.EXT + 2] & XFLAG.VAULT, "two house seats share one claim key and the house champion owes the vault Crown");
    assert.throws(() => claimable(d, champ === 1 ? "house-2" : "house-1"), /id16/, "another seat's callsign");
    const cl = claimable(d, `house-${champ}`);
    const mp = new PublicKey(m);
    assert.equal(cl.claimKey.toBase58(), claim.publicKey.toBase58());
    assert.equal(cl.arena.toBase58(), st.emu!.pdas.arena(5).toBase58());
    assert.equal(cl.asset.toBase58(), st.emu!.pdas.crown(mp).toBase58());
    // claim_message byte layout (vault.rs: domain 23 ‖ program 32 ‖ cluster ‖ arena ‖ match ‖ asset ‖ claimant ‖ len ‖ callsign)
    const cs = `house-${champ}`;
    const msg = claimMessage({ cluster: 0, arena: cl.arena, match: mp, asset: cl.asset, claimant: claim.publicKey, callsign: cs });
    assert.equal(msg.length, 23 + 32 + 1 + 32 * 4 + 1 + cs.length);
    assert.ok(msg.subarray(0, 23).equals(CLAIM_DOMAIN) && CLAIM_DOMAIN.toString() === "fallrush-arena-claim-v1");
    assert.ok(msg.subarray(23, 55).equals(ARENA_PROGRAM_ID.toBuffer()));
    assert.equal(msg[55], 0, "the localnet build's cluster byte");
    for (const [k, v] of [cl.arena, mp, cl.asset, claim.publicKey].entries()) assert.ok(msg.subarray(56 + 32 * k, 88 + 32 * k).equals(v.toBuffer()));
    assert.equal(msg[184], cs.length);
    assert.equal(msg.subarray(185).toString(), cs);
    // the Ed25519 instruction as verify_ed25519_before reads it: one signature, every index u16::MAX, key + message inside
    const [ed, ix] = claimIxs({ cluster: 0, arena: cl.arena, match: mp, asset: cl.asset, claimant: claim.publicKey, claimKey: claim, callsign: cs });
    assert.equal(ed.programId.toBase58(), "Ed25519SigVerify111111111111111111111111111");
    const e = ed.data, r16 = (o: number) => e.readUInt16LE(o);
    assert.equal(e[0], 1, "exactly one signature");
    const [sigOff, sigIx, pkOff, pkIx, msgOff, msgLen, msgIx] = [2, 4, 6, 8, 10, 12, 14].map(r16);
    assert.deepEqual([sigIx, pkIx, msgIx], [0xffff, 0xffff, 0xffff], "all inside this instruction");
    assert.ok(e.subarray(pkOff, pkOff + 32).equals(claim.publicKey.toBuffer()), "the receipt's claim key");
    assert.ok(e.subarray(msgOff, msgOff + msgLen).equals(msg), "the exact claim message");
    const spki = Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), claim.publicKey.toBuffer()]);
    assert.ok(verify(null, msg, createPublicKey({ key: spki, format: "der", type: "spki" }), e.subarray(sigOff, sigOff + 64)), "a valid Ed25519 signature");
    // claim_crown(callsign [32]) with ClaimCrown's account order (lib.rs)
    assert.ok(ix.data.subarray(0, 8).equals(disc("claim_crown")));
    assert.equal(ix.data.length, 8 + 32);
    assert.equal(ix.data.subarray(8, 8 + cs.length).toString(), cs);
    assert.ok(ix.data.subarray(8 + cs.length).equals(Buffer.alloc(32 - cs.length)), "zero padded");
    const keys = ix.keys.map((k) => [k.pubkey.toBase58(), k.isSigner, k.isWritable]);
    assert.deepEqual(keys, [
      [claim.publicKey.toBase58(), true, true], [m, false, true], [cl.asset.toBase58(), false, true],
      [st.emu!.pdas.vault(cl.arena).toBase58(), false, false], [MPL_CORE.toBase58(), false, false],
      [SystemProgram.programId.toBase58(), false, false], [SYSVAR_INSTRUCTIONS_PUBKEY.toBase58(), false, false],
    ]);
  } finally { await st.stop(); }
});

test("FIN-01 claim script: claimCrownOnChain refuses a non-local base RPC before any request", async () => {
  let calls = 0;
  const rpc = new Rpc(async () => { calls++; throw new Error("no request expected"); }, "t");
  for (const url of ["https://api.devnet.solana.com", "http://localhost.evil.com:8899", "http://10.0.0.1:8899"]) {
    await assert.rejects(claimCrownOnChain({ base: rpc, baseUrl: url, match: Keypair.generate().publicKey, callsign: "house-1", claimKey: Keypair.generate() }), /local stack only/, url);
  }
  assert.equal(calls, 0);
  assert.ok(isLocalRpc("http://127.0.0.1:8899") && isLocalRpc("http://localhost:8899/"));
});
