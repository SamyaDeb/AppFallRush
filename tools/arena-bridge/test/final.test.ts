// The final program (cp/e-settle f746af6, program-gated.md v1.2 + W3c + CP-07) against the bridge and its emulator:
// (1) gated starts need drop_queue + market_0..4 (6114); (2) a crank with another arena's EventLog is a no-op;
// (3) W3c join_agent (claim key, callsign, the Match last; a wallet needs a callsign); (4) a Completed gated match
// needs its receipt, finalize_match_action mints the vault Crown, the mint_rewards(13) retry when it did not;
// (5) the one-beat drop lag, buy_drop closed once over != 0, the Champion lock; (6) abort = [abort_match, abort_arena].
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey, Transaction, type TransactionInstruction } from "@solana/web3.js";
import { createHash } from "node:crypto";
import { startEmulated, type Stack } from "../src/app.ts";
import { Emulator } from "../src/emulator/chain.ts";
import { ARENA_PROGRAM_ID, ProgramIx, arenaKeys, cuLimit } from "../src/ix.ts";
import { ARENA, MATCH, N, RFLAG, WORLD, XFLAG } from "../src/layout.ts";
import { EconIx, ONE_RUSH } from "../src/markets.ts";
import { Rpc, RpcError } from "../src/rpc.ts";
import { Client, TOKEN, commitOf, salt, tmp } from "./helpers.ts";

const fast = { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 };
const R = (n: number) => BigInt(n) * ONE_RUSH;
const cs = (s: string) => { const b = Buffer.alloc(32); Buffer.from(s).copy(b); return b; };
async function until(f: () => boolean, ms = 20_000, what = "condition") {
  const t0 = Date.now();
  while (!f()) { if (Date.now() - t0 > ms) throw new Error(`timeout: ${what}`); await new Promise((r) => setTimeout(r, 25)); }
}
const customOf = (e: unknown) => { const ie = ((e as RpcError)?.data as any)?.err?.InstructionError; return ie ? (typeof ie[1] === "object" ? ie[1].Custom ?? ie[1] : ie[1]) : String(e); };
async function send(emu: Emulator, ixs: TransactionInstruction[], signers: Keypair[]): Promise<{ sig?: string; code?: unknown }> {
  const rpc = new Rpc(emu.transport(), "test");
  const { blockhash } = await rpc.getLatestBlockhash();
  const tx = new Transaction({ feePayer: signers[0].publicKey, recentBlockhash: blockhash }).add(...ixs);
  tx.sign(...signers);
  try { return { sig: await rpc.sendTransaction(tx.serialize(), false) }; } catch (e) { return { code: customOf(e) }; }
}

/** An arena in LOBBY with a dealt Match and one W3c agent seat (slot 0), driven by hand. */
async function lobby() {
  const auth = Keypair.generate();
  const emu = new Emulator({ authority: auth.publicKey, vrfMs: 10, slotMs: 50, ticksPerCrank: 60 });
  const p = emu.pdas, arena = emu.setupArena(5);
  emu.setupArena(6);
  const a = emu.get(arena)!.data;
  const keys = arenaKeys(p, 5, Array.from({ length: 5 }, (_, i) => new PublicKey(a.subarray(ARENA.MAPS + 32 * i, ARENA.MAPS + 32 * i + 32))));
  const x = new ProgramIx(p), e = new EconIx(p);
  const id = Buffer.alloc(16, 9), m = p.match(id);
  const ok = async (ixs: TransactionInstruction[], signers: Keypair[] = [auth]) => { const r = await send(emu, ixs, signers); assert.ok(r.sig, `${r.code}`); return r.sig!; };
  await ok([x.createMatch(auth.publicKey, id, Buffer.alloc(32), N)]);
  await ok([x.delegateMatch(auth.publicKey, id, Keypair.generate().publicKey)]);
  await ok([x.openLobby(auth.publicKey, keys, m)]);
  await ok([e.openMarkets(auth.publicKey, keys, m)]);
  await ok([x.requestDeal(auth.publicKey, m, Keypair.generate().publicKey)]);
  await until(() => { emu.transport()("getSlot", []); return emu.get(m)!.data[MATCH.STATUS] === 2; }, 5_000, "dealt");
  await ok([x.setGate(auth.publicKey, keys, 1, 1)]);
  return { emu, auth, keys, m, x, e, ok, p };
}

test("(1) gated start_sim / start_final need drop_queue + market_0..4 as remaining accounts (6114 otherwise)", async () => {
  const { emu, auth, keys, m, x, ok } = await lobby();
  await ok([x.joinAgent(auth.publicKey, keys, 0, Keypair.generate().publicKey, Keypair.generate().publicKey, m, cs("agent-0"))]);
  const bare = x.startSim(auth.publicKey, keys, m); bare.keys.splice(5);
  assert.equal((await send(emu, [cuLimit(1_400_000), bare], [auth])).code, 6114, "without the econ accounts");
  const other = x.startFinal(auth.publicKey, keys, m, [0, 1, 3]); other.keys[6] = { pubkey: emu.pdas.market(6, 0), isSigner: false, isWritable: false };
  assert.equal((await send(emu, [cuLimit(1_400_000), other], [auth])).code, 6114, "another arena's market_0");
  assert.equal(x.startFinal(auth.publicKey, keys, m, [0, 1, 3]).keys.length, 5 + 6, "the bridge's builder passes all six");
  await ok([cuLimit(1_400_000), x.startFinal(auth.publicKey, keys, m, [0, 1, 3])]);
  assert.equal(emu.get(m)!.data[MATCH.EXT + 2] & XFLAG.GATED, XFLAG.GATED, "the gated start marks the receipt extension GATED");
});

test("(2) every crank passes this arena's own EventLog; another arena's is a BAD_ACCOUNTS no-op", async () => {
  const { emu, auth, keys, m, x, ok } = await lobby();
  await ok([x.joinAgent(auth.publicKey, keys, 0, Keypair.generate().publicKey, Keypair.generate().publicKey, m, cs("agent-0"))]);
  await ok([cuLimit(1_400_000), x.startSim(auth.publicKey, keys, m)]);
  await new Promise((r) => setTimeout(r, 60));
  await ok([x.advanceBeat(auth.publicKey, keys, 0)]);
  const w = () => emu.get(keys.world)!.data;
  const t0 = w().readUInt32LE(WORLD.TICK);
  const crank = x.crank(keys, m, 6000);
  assert.equal(crank.keys[2].pubkey.toBase58(), emu.pdas.evlog(keys.arena).toBase58(), "the builder: this arena's EventLog");
  const foreign = x.crank(keys, m, 5999); foreign.keys[2] = { pubkey: emu.pdas.evlog(emu.pdas.arena(6)), isSigner: false, isWritable: true };
  await ok([cuLimit(1_400_000), foreign]);
  assert.deepEqual([w()[WORLD.LAST_CODE], w().readUInt32LE(WORLD.TICK)], [3, t0], "no-op, nothing written");
  await ok([cuLimit(1_400_000), crank]);
  assert.ok(w().readUInt32LE(WORLD.TICK) > t0);
});

test("(3) W3c join_agent: wallet = claim key and callsign + the Match last; a wallet needs a callsign; the v1.2-P form is refused", async () => {
  const { emu, auth, keys, m, x, ok, p } = await lobby();
  const claim = Keypair.generate().publicKey;
  assert.equal((await send(emu, [x.joinAgent(auth.publicKey, keys, 1, Keypair.generate().publicKey, claim, m)], [auth])).code, 6113, "a claim key without a callsign");
  assert.equal((await send(emu, [x.joinAgent(auth.publicKey, keys, 1, Keypair.generate().publicKey, claim, m, cs("bad name"))], [auth])).code, 6113, "callsign charset");
  const legacy = new ProgramIx(p, "1.2", false);
  assert.equal((await send(emu, [legacy.joinAgent(auth.publicKey, keys, 1, Keypair.generate().publicKey, claim, m)], [auth])).code, "InvalidInstructionData", "the v1.2-P signature");
  const j = x.joinAgent(auth.publicKey, keys, 1, Keypair.generate().publicKey, claim, m, cs("seat-1"));
  assert.deepEqual([j.keys.length, j.keys[5].pubkey.toBase58(), j.keys[5].isWritable, j.data.length], [6, m.toBase58(), true, 8 + 1 + 32 + 32]);
  await ok([j]);
  assert.equal(new PublicKey(emu.get(keys.arena)!.data.subarray(ARENA.WALLETS + 32, ARENA.WALLETS + 64)).toBase58(), claim.toBase58());
  const id16 = createHash("sha256").update("fallrush-arena-agent-v1").update("seat-1").digest().subarray(0, 16);
  assert.ok(emu.get(m)!.data.subarray(MATCH.EXT + 36 + 16, MATCH.EXT + 36 + 32).equals(id16), "id16 of slot 1");
  await ok([x.joinAgent(auth.publicKey, keys, 2, Keypair.generate().publicKey, PublicKey.default, m, cs("seat-2"))]); // claim_key null
});

async function playToSettle(st: Stack, c: Client, agentMask: number, finalAlive: number, seats: unknown[]) {
  const cr = await c.create({ agent_mask: agentMask, final_alive: finalAlive, seats });
  assert.equal(cr.status, 200, JSON.stringify(cr.body));
  const { arena, match: m } = cr.body;
  const slots = [...Array(12).keys()].filter((s) => (agentMask >> s) & 1);
  let w = (await c.world(m)).body;
  for (let b = 0; w.phase < 11; b++) {
    await Promise.all(slots.map((s) => c.commit(m, b, s, commitOf(arena, m, s, b))));
    await Promise.all(slots.map((s) => c.reveal(m, b, s, 0, -1, salt(m, s, b))));
    assert.equal((await c.advance(m, b)).status, 200);
    w = await c.awaitGate(m, b);
  }
  await until(() => st.pusher.sent.some((e) => e.kind === "Settled"), 30_000, "Settled");
  return m as string;
}

test("(4) an agent champion with a claim key: write_receipt (VAULT) → finalize_match_action mints the Crown to the vault", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const claim = Keypair.generate().publicKey.toBase58();
    const m = await playToSettle(st, new Client(st.url), 0b1110, 0b1110, [{ slot: 3, claim_key: claim, callsign: "champ-3" }, { slot: 1, claim_key: null, callsign: "s1" }]);
    const d = st.emu!.get(m)!.data;
    assert.equal(st.emu!.get(m)!.owner, ARENA_PROGRAM_ID.toBase58(), "back on Solana");
    assert.ok(d[MATCH.RECEIPT] & RFLAG.WRITTEN && d[MATCH.EXT + 2] & XFLAG.VAULT && d[MATCH.RECEIPT] & RFLAG.CROWN_MINTED, "receipt WRITTEN, VAULT, Crown minted");
    assert.deepEqual(st.emu!.econ.crowns.map((x) => x.by), ["action"]);
    assert.equal(st.emu!.applied.get("finalize_match_action"), 1);
    assert.equal(st.emu!.applied.get("finalize_match") ?? 0, 0);
    assert.ok(!st.emu!.landedIx.some((x) => x.names.includes("econ:11")), "no retry needed");
  } finally { await st.stop(); }
});

test("(4) the Magic Action did not mint: the bridge retries mint_rewards what = 13 to [\"vault\", arena] on Solana", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    st.emu!.faults.actionMintFails = true;
    const m = await playToSettle(st, new Client(st.url), 0b1110, 0b1110, [{ slot: 3, claim_key: Keypair.generate().publicKey.toBase58(), callsign: "champ-3" }]);
    // review H2: the Crown is a background step after Settled (crownWaitMs, then the retry)
    await until(() => st.pusher.sent.some((e) => e.kind === "CrownToVault"), 20_000, "CrownToVault");
    assert.deepEqual(st.emu!.econ.crowns.map((x) => x.by), ["retry"]);
    const ev = st.pusher.sent.find((e) => e.kind === "CrownToVault")!;
    assert.equal(ev.vault, st.emu!.pdas.vault(st.emu!.pdas.arena(5)).toBase58());
    assert.equal(st.emu!.get(m)!.data[MATCH.RECEIPT] & RFLAG.CROWN_MINTED, RFLAG.CROWN_MINTED);
  } finally { await st.stop(); }
});

test("(4) a Completed gated match cannot finalize without its receipt (ReceiptNotReady); no claim key → no VAULT, no Crown", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const m = await playToSettle(st, new Client(st.url), 0b1110, 0b1110, []); // the gateway sends claim_key null
    const d = st.emu!.get(m)!.data;
    assert.equal(d[MATCH.EXT + 2] & XFLAG.VAULT, 0);
    assert.ok(d[MATCH.RECEIPT] & RFLAG.NO_CROWN);
    assert.equal(st.emu!.econ.crowns.length, 0);
    // the rule itself: finalize_match_action on a Completed GATED Match whose receipt is not written
    const md = Buffer.from(d); md[MATCH.RECEIPT] &= ~RFLAG.WRITTEN;
    assert.equal(st.emu!.econ.finalizeErr(md, true), 6038);
  } finally { await st.stop(); }
});

test("(5) CP-07: drops lag one beat (drop_next), buy_drop closed once over != 0, Champion locked while RUSH or a reveal", async () => {
  const { emu, auth, keys, m, x, e, ok } = await lobby();
  for (const s of [0, 1, 3]) await ok([x.joinAgent(auth.publicKey, keys, s, Keypair.generate().publicKey, PublicKey.default, m, cs(`seat-${s}`))]);
  await ok([cuLimit(1_400_000), x.startFinal(auth.publicKey, keys, m, [0, 1, 3])]);
  const fan = Keypair.generate();
  emu.econ.fundChips(fan.publicKey, R(100));
  const a = () => emu.get(keys.arena)!.data;
  assert.equal(a()[ARENA.DROP_NEXT], 0, "zero at open_first_beat");
  let nonce = 0, beat = 0;
  const step = async () => {
    await new Promise((r) => setTimeout(r, 60));
    await ok([x.advanceBeat(auth.publicKey, keys, beat++)]);
    while (a()[ARENA.GATE_REACHED] !== 1) await ok([cuLimit(1_400_000), x.crank(keys, m, 6000 - (nonce++ % 500))]);
  };
  while (emu.get(keys.world)!.data[WORLD.ROUND_PHASE] !== 3 || a()[ARENA.BEAT] === 0) await step();
  assert.equal((await send(emu, [e.placeBet(fan.publicKey, fan.publicKey, keys, 0, m, 1, R(2))], [fan])).code, 6030, "Champion locked in RUSH (gated)");
  await ok([e.buyDrop(fan.publicKey, fan.publicKey, keys, 1)], [fan]);
  await step();
  assert.deepEqual([a()[ARENA.DROP_CUT], a()[ARENA.DROP_NEXT]], [0, 1], "announced at the first advance after the purchase, not cut");
  await step();
  assert.deepEqual([a()[ARENA.DROP_CUT], a()[ARENA.DROP_NEXT]], [1, 1], "cut at the next one");
  a()[ARENA.OVER] = 1; // DONE reached (the gated tick sets it)
  emu.econ.fundChips(fan.publicKey, R(100));
  assert.equal((await send(emu, [e.buyDrop(fan.publicKey, fan.publicKey, keys, 2)], [fan])).code, 6035, "DropClosed once over != 0");
});

test("(5) CP-07: the Champion lock also holds outside RUSH while the open beat has a reveal", async () => {
  const { emu, auth, keys, m, x, e, ok } = await lobby();
  await ok([x.joinAgent(auth.publicKey, keys, 0, Keypair.generate().publicKey, PublicKey.default, m, cs("seat-0"))]);
  await ok([cuLimit(1_400_000), x.startSim(auth.publicKey, keys, m)]);
  const fan = Keypair.generate();
  emu.econ.fundChips(fan.publicKey, R(100));
  const bet = () => send(emu, [e.placeBet(fan.publicKey, fan.publicKey, keys, 0, m, 1, R(2))], [fan]);
  const open = await bet();
  emu.get(keys.arena)!.data.writeUInt16LE(1, ARENA.REVEAL_MASK); // a reveal of the open beat landed
  assert.equal((await send(emu, [e.placeBet(fan.publicKey, fan.publicKey, keys, 0, m, 1, R(3))], [fan])).code, 6030, "locked by the reveal");
  assert.ok(open.sig || open.code !== 6030, `before the reveal the lock did not apply (${open.code})`);
});

test("(6) abort = [abort_match, abort_arena] in one transaction, no crank; abort_arena sets over = 2", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], walSync: false });
  try {
    const c = new Client(st.url);
    const { match: m } = (await c.create({ agent_mask: 0b11 })).body;
    const r = await c.job("POST", `/v1/matches/${m}/abort`, { reason: "t" }, `abort:${m}`);
    assert.equal(r.status, 200);
    const tx = st.emu!.landedIx.find((x) => x.sig === r.body.tx)!;
    assert.deepEqual(tx.names.filter((n) => n !== "other"), ["abort_match", "abort_arena"]);
    assert.equal((await c.world(m)).body.over, 2);
  } finally { await st.stop(); }
});
