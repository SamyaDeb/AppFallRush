// Track F (docs/arena/interfaces/markets.md): the bridge opens the 5 markets per match, settles them from chain
// results before finalize (Champion from the program, Qualify per round, refunds on abort and on an early end), writes
// the receipt, commits the econ accounts through the fee vault (top-up first), reports Chaos Drop purchases, and a drop
// bought while beat b runs lands at beat b + 1's first tick and cannot be skipped by a crank.
// The chain is the emulator (src/emulator/econ.ts ports econ.rs settle / owed / payout, bet_window, buy_drop and the
// gated drop ingestion); the program's own tests are crates/rush-core-sbf-check/tests/{econ,gated}.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey, Transaction, type TransactionInstruction } from "@solana/web3.js";
import { createHash } from "node:crypto";
import { startEmulated, type Stack } from "../src/app.ts";
import { Emulator } from "../src/emulator/chain.ts";
import { SLOT } from "../src/emulator/econ.ts";
import { loadFixture } from "../src/emulator/fixture.ts";
import { ARENA_PROGRAM_ID, Pdas, ProgramIx, arenaKeys, cuLimit } from "../src/ix.ts";
import { ARENA, MATCH, N, WORLD } from "../src/layout.ts";
import { DQ, EconIx, LABEL, MSTATUS, ONE_RUSH, decodeDropQueue, decodeMarket, dropqTopup, owed, rentExempt, settleBatches, type MarketView } from "../src/markets.ts";
import { Rpc, RpcError } from "../src/rpc.ts";
import { Client, TOKEN, commitOf, playBeat, salt, tmp } from "./helpers.ts";

const fast = { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 };
const R = (n: number) => BigInt(n) * ONE_RUSH;
const kinds = (st: Stack) => st.pusher.sent.map((e) => e.kind as string);
async function until(f: () => boolean, ms = 20_000, what = "condition") {
  const t0 = Date.now();
  while (!f()) { if (Date.now() - t0 > ms) throw new Error(`timeout: ${what}`); await new Promise((r) => setTimeout(r, 25)); }
}
const customOf = (e: unknown) => { const d = (e as RpcError)?.data as any; const ie = d?.err?.InstructionError; return ie ? (typeof ie[1] === "object" ? ie[1].Custom ?? ie[1] : ie[1]) : String(e); };
/** A transaction signed by `signers` (the first pays) straight to the emulator: what a phone / `/live` sends. */
async function send(emu: Emulator, ixs: TransactionInstruction[], signers: Keypair[]): Promise<{ sig?: string; code?: unknown }> {
  const rpc = new Rpc(emu.transport(), "test");
  const { blockhash } = await rpc.getLatestBlockhash();
  const tx = new Transaction({ feePayer: signers[0].publicKey, recentBlockhash: blockhash }).add(...ixs);
  tx.sign(...signers);
  try { return { sig: await rpc.sendTransaction(tx.serialize(), false) }; } catch (e) { return { code: customOf(e) }; }
}
function market(emu: Emulator, id: number, k: number): MarketView { return decodeMarket(emu.get(new EconIx(emu.pdas).e.market(id, k))!.data); }
// ------------------------------------------------------------------ pure parts
test("plans: settle batches, pro-rata payout with rounding, refunds, top-up rule", () => {
  const base = { match: "M", status: MSTATUS.OPEN, bets: [] as MarketView["bets"] } as unknown as MarketView;
  assert.deepEqual(settleBatches({ ...base }, "M"), [[]], "a market without bets still needs one settle (→ PAID)");
  assert.equal(settleBatches({ ...base, status: MSTATUS.PAID }, "M"), null);
  assert.equal(settleBatches({ ...base }, "other"), null, "not this match's market");
  const bets = Array.from({ length: 30 }, (_, i) => ({ wallet: `w${i % 25}`, amount: 1n, outcome: 0, paid: i === 0 ? 1 : 0 }));
  assert.deepEqual(settleBatches({ ...base, bets }, "M")!.map((b) => b.length), [12, 12, 1], "unique unpaid wallets, 12 per tx");
  // 3 stakes on the winner: 10, 10, 10 of a pool of 100 → 33 each, 1 dust
  const mk = { refund: 0, winners: 1 << 2, winningStake: R(30), pool: R(100) };
  assert.equal(owed(mk, { amount: R(10), outcome: 2 }), 33_333_333n);
  assert.equal(owed(mk, { amount: R(10), outcome: 1 }), 0n);
  assert.equal(owed({ ...mk, refund: 1 }, { amount: R(10), outcome: 1 }), R(10), "refund = the stake");
  const rent = rentExempt(DQ.LEN);
  assert.equal(dropqTopup(rent + 18_000_000, rent, 10e9), 0, "3 matches of fees left: no top-up");
  assert.equal(dropqTopup(rent + 1_000_000, rent, 10e9), 71_000_000, "to 12 matches (6 accounts × 1,000,000 each)");
  assert.equal(dropqTopup(rent, rent, 0.5e9 + 1), 0, "never below the wallet's keep");
});

test("instruction shapes: the crank always carries the DropQueue at index 21; commit_econ is a = 1 with the fee vault", () => {
  const p = new Pdas(), keys = arenaKeys(p, 5, Array.from({ length: 5 }, (_, i) => new PublicKey(Buffer.alloc(32, i + 1))));
  const m = p.match(Buffer.alloc(16, 1));
  const cr = new ProgramIx(p, "1.2").crank(keys, m, 6000);
  assert.equal(cr.keys[21].pubkey.toBase58(), keys.drops.toBase58());
  const adv = new ProgramIx(p, "1.2").advanceBeat(Keypair.generate().publicKey, keys, 0);
  assert.equal(adv.keys[adv.keys.length - 1].pubkey.toBase58(), keys.drops.toBase58(), "advance_beat: the DropQueue PDA (P2)");
  const e = new EconIx(p), v = new PublicKey("mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev");
  const ce = e.commitEcon(Keypair.generate().publicKey, keys, [e.e.market(5, 0)], v);
  assert.equal(ce.data[8], 16); assert.equal(ce.data.readBigUInt64LE(9), 1n, "a = 1");
  assert.deepEqual(ce.keys.slice(1).map((k) => k.pubkey.toBase58()), [e.e.market(5, 0), keys.drops, new PublicKey("MagicContext1111111111111111111111111111111"), e.e.feeVault(v), new PublicKey("Magic11111111111111111111111111111111111111")].map((k) => k.toBase58()));
  assert.ok(ce.keys.slice(1, 5).every((k) => k.isWritable));
  const disc = createHash("sha256").update("global:econ").digest().subarray(0, 8);
  assert.deepEqual([...e.settle(Keypair.generate().publicKey, keys, 0, m, []).data.subarray(0, 9)], [...disc, 8]);
});

// ------------------------------------------------------------------ the bridge over the emulator
test("settlement from chain results over the mirrored Match: real windows (Qualify(1) pre-start, Qualify(2) in the round-1 intermission, FinalWinner + Champion in the Final's intro, closed in RUSH), payouts, receipt, finalize, fee-vault commits + top-up", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: { ...fast, w3c: true }, arenaIds: [5], version: "1.2", cfg: { betHoldMs: 2_500, w3c: true }, walSync: false });
  try {
    const emu = st.emu!, c = new Client(st.url);
    const [alice, bob, carol] = [Keypair.generate(), Keypair.generate(), Keypair.generate()];
    for (const k of [alice, bob, carol]) emu.econ.fundChips(k.publicKey, R(1000));
    const dqKey = emu.pdas.drops(emu.pdas.arena(5)).toBase58();
    emu.lamports.set(dqKey, rentExempt(DQ.LEN) + 1_000_000); // a short runway: the bridge tops it up
    emu.lamports.set(st.bridge.d.baseLane.payer.publicKey.toBase58(), 5_000_000_000);
    const crP = c.create({ agent_mask: 0b1111 });
    await until(() => kinds(st).includes("MarketsOpened"), 10_000, "MarketsOpened");
    const ix = new EconIx(emu.pdas), keys = st.bridge.matches.values().next().value!.keys, m = st.bridge.matches.values().next().value!.m;
    const try_ = (who: Keypair, k: number, slot: number, n: number) => send(emu, [ix.placeBet(who.publicKey, who.publicKey, keys, k, m, slot, R(n))], [who]);
    const bet = async (who: Keypair, k: number, slot: number, n: number) => { const r = await try_(who, k, slot, n); assert.ok(r.sig, `bet ${k}/${slot}: ${r.code}`); };
    // the pre-start hold (betHoldMs): Champion and Qualify(1) are open
    await bet(alice, 0, 3, 10); await bet(bob, 0, 1, 30); await bet(carol, 0, 3, 20);
    await bet(alice, 2, 3, 6); await bet(bob, 2, 9, 4);
    assert.equal((await try_(bob, 1, 1, 5)).code, 6030, "FinalWinner is not open before the Final");
    assert.equal((await try_(bob, 3, 1, 5)).code, 6030, "Qualify(2) is not open before round 1 resolved");
    assert.equal((await send(emu, [ix.placeBet(bob.publicKey, alice.publicKey, keys, 0, m, 1, R(5))], [bob])).code, 6000, "another wallet's chips need its session token");
    const cr = await crP;
    assert.equal(cr.status, 200, JSON.stringify(cr.body));
    assert.equal((await try_(alice, 2, 3, 1)).code, 6030, "Qualify(1) closed at the start");
    const fan = Keypair.generate(); emu.econ.fundChips(fan.publicKey, R(100));
    // the script (emulator/econ.ts planState): 4 rounds of 6 beats; after beat 5 the round-1 intermission, after beat 18
    // the Final's intro, after beat 19 its RUSH; out: 11,10,9,8 in round 1, 7,6,5 in round 2, 4,2 in round 3, 1,0 in 4
    const hooks: Record<number, () => Promise<void>> = {
      2: async () => {
        assert.equal((await try_(alice, 3, 6, 5)).code, 6030, "Qualify(2) closed during round 1's RUSH");
        assert.equal((await send(emu, [ix.buyDrop(fan.publicKey, fan.publicKey, keys, 2)], [fan])).code, 6035, "no Chaos Drop in rounds 1-3");
      },
      5: async () => { await bet(alice, 3, 6, 5); await bet(bob, 3, 0, 5); assert.equal((await try_(bob, 3, 9, 5)).code, 6006, "slot 9 is out"); },
      18: async () => { await bet(carol, 1, 3, 10); await bet(bob, 0, 0, 5); assert.equal((await try_(bob, 1, 4, 5)).code, 6006, "FinalWinner: finalists only"); },
      19: async () => { assert.equal((await try_(bob, 0, 0, 5)).code, 6030, "Champion closed at the Final's RUSH"); assert.equal((await try_(bob, 1, 0, 5)).code, 6030, "FinalWinner closed at the RUSH"); },
    };
    let w = (await c.world(cr.body.match)).body;
    for (let b = 0; w.phase < 11; b++) { w = await playBeat(c, cr.body.arena, cr.body.match, b, w.elig_mask); await hooks[b]?.(); }
    await until(() => kinds(st).includes("Settled") && kinds(st).includes("EconCommitted"), 20_000, "Settled + EconCommitted");
    // Champion: pool 65, winning stake 30 on slot 3 → alice 10·65/30, carol 20·65/30 (rounded down); Qualify(1) pool 10 →
    // alice; Qualify(2) pool 10: slot 0 (out in round 4) qualifies, slot 6 (round 2) does not → bob; FinalWinner → carol
    assert.deepEqual([alice, bob, carol].map((k) => emu.econ.balance(k.publicKey)), [1_010_666_666n, R(966), 1_023_333_333n]);
    const ch = market(emu, 5, 0), q1 = market(emu, 5, 2), q2 = market(emu, 5, 3);
    assert.deepEqual([ch.status, ch.label, ch.refund, ch.winners, q1.winners & 0xf08, q2.winners & 0x0e1], [MSTATUS.PAID, LABEL.PROGRAM, 0, 1 << 3, 0x008, 0x001]);
    assert.equal(market(emu, 5, 4).status, MSTATUS.PAID, "empty Qualify(3) closed");
    assert.ok(emu.get(cr.body.match)!.data[295] & 1, "receipt WRITTEN");
    // order: every settle, then the receipt, then finalize_match (the Match leaves the rollup only with markets paid)
    const seq = emu.landedIx.filter((x) => !x.err).flatMap((x) => x.names).filter((n) => ["econ:8", "econ:10", "finalize_match_action", "p6:16", "topup"].includes(n));
    assert.equal(seq.indexOf("finalize_match_action"), seq.lastIndexOf("econ:8") + 2, JSON.stringify(seq));
    assert.equal(seq[seq.indexOf("finalize_match_action") - 1], "econ:10");
    const ev = st.pusher.sent.find((e) => e.kind === "EconCommitted")!;
    assert.equal((ev.txs as string[]).length, 6, "5 Markets + DropQueue, one per transaction");
    assert.ok(String(ev.topup).length > 40, "topped up first");
    assert.ok(seq.indexOf("topup") < seq.indexOf("p6:16"));
    assert.equal(emu.lamports.get(dqKey), rentExempt(DQ.LEN) + 72_000_000, "rent on the DropQueue's 416 B");
    assert.deepEqual([...emu.econ.commits.values()], [1, 1, 1, 1, 1, 1]);
    const ms = st.pusher.sent.find((e) => e.kind === "MarketsSettled")!;
    assert.deepEqual((ms.markets as any[]).map((x) => x.label), [1, 1, 1, 1, 5]);
    assert.equal((ms.txs as string[]).length, emu.landedIx.filter((x) => !x.err && x.names.includes("econ:8")).length, "every settle signature");
    assert.ok(kinds(st).indexOf("MarketsSettled") < kinds(st).indexOf("Settled"));
    await until(() => !!st.bridge.d.wal.matches.get(cr.body.match)!.econDone, 5_000, "econ step done in the WAL");
  } finally { await st.stop(); }
});

test("abort: every stake refunded in full before finalize (label aborted), no Crown, the arena free again", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], version: "1.2", cfg: { betHoldMs: 1_500 }, walSync: false });
  try {
    const emu = st.emu!, c = new Client(st.url);
    const [alice, bob] = [Keypair.generate(), Keypair.generate()];
    for (const k of [alice, bob]) emu.econ.fundChips(k.publicKey, R(100));
    const crP = c.create({ agent_mask: 0b11 });
    await until(() => kinds(st).includes("MarketsOpened"), 10_000, "MarketsOpened");
    const ctx = st.bridge.matches.values().next().value!, ix = new EconIx(emu.pdas);
    for (const [who, k, slot, n] of [[alice, 0, 1, 7], [bob, 0, 0, 13], [bob, 2, 1, 9]] as const) assert.ok((await send(emu, [ix.placeBet(who.publicKey, who.publicKey, ctx.keys, k, ctx.m, slot, R(n))], [who])).sig);
    const cr = await crP;
    const { arena, match: m } = cr.body;
    await playBeat(c, arena, m, 0, 0b11);
    await send(emu, [ix.placeBet(alice.publicKey, alice.publicKey, ctx.keys, 0, ctx.m, 0, R(3))], [alice]); // Champion is open in rounds 1–3
    assert.equal(emu.econ.balance(alice.publicKey), R(90));
    assert.equal((await c.job("POST", `/v1/matches/${m}/abort`, { reason: "test" }, `abort:${m}`)).status, 200);
    await until(() => emu.get(m)!.owner === ARENA_PROGRAM_ID.toBase58(), 15_000, "finalized");
    assert.deepEqual([emu.econ.balance(alice.publicKey), emu.econ.balance(bob.publicKey)], [R(100), R(100)], "every stake back");
    for (const k of [0, 2]) assert.deepEqual([market(emu, 5, k).label, market(emu, 5, k).refund, market(emu, 5, k).status], [LABEL.ABORTED, 1, MSTATUS.PAID]);
    const seq = emu.landedIx.filter((x) => !x.err).flatMap((x) => x.names);
    assert.ok(seq.lastIndexOf("econ:8") < seq.indexOf("finalize_match_action"), "settled before finalize");
    assert.ok(!kinds(st).includes("Settled") && kinds(st).includes("Aborted") && kinds(st).includes("MarketsSettled"));
    await until(() => kinds(st).includes("EconCommitted"), 10_000, "EconCommitted");
    assert.equal((await c.create({ agent_mask: 1 })).status, 200, "the arena is leased again (its markets reopen for the next match)");
    assert.equal(market(emu, 5, 0).status, MSTATUS.OPEN);
  } finally { await st.stop(); }
});

test("early end (harden #12): champion crowned in round 1 → Qualify(2) / Qualify(3) refund every stake, Qualify(1) pays", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: { ...fast, w3c: true }, arenaIds: [5], version: "1.2", cfg: { betHoldMs: 1_500, w3c: true }, walSync: false });
  try {
    const emu = st.emu!, c = new Client(st.url);
    const [alice, bob] = [Keypair.generate(), Keypair.generate()];
    for (const k of [alice, bob]) emu.econ.fundChips(k.publicKey, R(100));
    emu.econ.results = { currentRound: 1, slots: Array.from({ length: N }, (_, s) => (s === 3 ? { state: SLOT.ALIVE, round: 1 } : { state: SLOT.ELIMINATED, round: 1 })) };
    const crP = c.create({ agent_mask: 0b1111 });
    await until(() => kinds(st).includes("MarketsOpened"), 10_000, "MarketsOpened");
    const ctx = st.bridge.matches.values().next().value!, ix = new EconIx(emu.pdas);
    const bet = async (who: Keypair, k: number, slot: number, n: number) => assert.ok((await send(emu, [ix.placeBet(who.publicKey, who.publicKey, ctx.keys, k, ctx.m, slot, R(n))], [who])).sig, `bet ${k}`);
    await bet(alice, 2, 3, 10); await bet(bob, 2, 0, 10); // Qualify(1): slot 3 qualifies, slot 0 does not
    const cr = await crP;
    // Qualify(2) in round 1's intermission (after beat 5), Qualify(3) in round 2's (after beat 11): real windows
    const hooks: Record<number, () => Promise<void>> = { 5: async () => { await bet(alice, 3, 3, 5); await bet(bob, 3, 1, 5); }, 11: () => bet(bob, 4, 3, 8) };
    let w = (await c.world(cr.body.match)).body;
    for (let b = 0; w.phase < 11; b++) { w = await playBeat(c, cr.body.arena, cr.body.match, b, w.elig_mask); await hooks[b]?.(); }
    // end_sim then writes the override result: the champion crowned with the match in round 1 (the harden #12 case)
    await until(() => kinds(st).includes("Settled"), 20_000, "Settled");
    assert.deepEqual([market(emu, 5, 3).label, market(emu, 5, 3).refund, market(emu, 5, 4).label, market(emu, 5, 4).refund], [LABEL.NO_WINNER, 1, LABEL.NO_WINNER, 1]);
    assert.deepEqual([market(emu, 5, 2).label, market(emu, 5, 2).winners], [LABEL.PROGRAM, 1 << 3]);
    // alice: −10 −5, Qualify(1) pool 20 all hers (+20), Qualify(2) refund +5 → 110; bob: −10 −5 −8, refunds +5 +8 → 90
    assert.deepEqual([emu.econ.balance(alice.publicKey), emu.econ.balance(bob.publicKey)], [R(110), R(90)]);
  } finally { await st.stop(); }
});

test("Chaos Drop (final_only, the Final RUSH, on_sale) bought while beat b runs: DropBought pushed, announced at advance(b+1), cut at advance(b+2) (CP-07 one-beat lag), in the World at beat b+2's first tick", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], version: "1.2", walSync: false });
  try {
    const emu = st.emu!, c = new Client(st.url), f = loadFixture();
    const fan = Keypair.generate();
    emu.econ.fundChips(fan.publicKey, R(200));
    const cr = await c.create({ agent_mask: 0b111, final_alive: 0b111 }); // final_only: the Final's RUSH from beat 3
    const { arena, match: m } = cr.body;
    const ctx = st.bridge.matches.get(m)!, ix = new EconIx(emu.pdas);
    for (let b = 0; b < 5; b++) {
      await playBeat(c, arena, m, b, 0b111);
      if (b === 0) assert.equal((await send(emu, [ix.buyDrop(fan.publicKey, fan.publicKey, ctx.keys, 2)], [fan])).code, 6035, "the Final's intro: not on sale");
    }
    assert.equal((await send(emu, [ix.buyDrop(fan.publicKey, fan.publicKey, ctx.keys, 4)], [fan])).code, 6035, "Sweeper Rush only from t30 600");
    // beat 5: decisions, advance (beat 5 runs), then the purchase
    const slots = [0, 1, 2];
    await Promise.all(slots.map((s) => c.commit(m, 5, s, commitOf(arena, m, s, 5))));
    await Promise.all(slots.map((s) => c.reveal(m, 5, s, 0, -1, salt(m, s, 5))));
    assert.equal((await c.advance(m, 5)).status, 200);
    const buy = await send(emu, [ix.buyDrop(fan.publicKey, fan.publicKey, ctx.keys, 2)], [fan]);
    assert.ok(buy.sig, String(buy.code));
    assert.equal(emu.econ.balance(fan.publicKey), R(160), "Bumper Rain: 40 RUSH");
    assert.equal((await send(emu, [ix.buyDrop(fan.publicKey, fan.publicKey, ctx.keys, 3)], [fan])).code, 6037, "cooldown 150 ticks");
    await c.awaitGate(m, 5);
    await until(() => kinds(st).includes("DropBought"), 5_000, "DropBought");
    const db = st.pusher.sent.find((e) => e.kind === "DropBought")!;
    assert.deepEqual([db.index, db.kind_id, db.by], [0, 2, fan.publicKey.toBase58()]);
    assert.equal(emu.econ.dropLog.length, 0, "not in the World during beat 5");
    await playBeat(c, arena, m, 6, 0b111);
    assert.equal(emu.econ.dropLog.length, 0, "announced at advance(6) (drop_next), not yet in the World");
    assert.equal((await c.world(m)).body.drop_next, 1);
    await playBeat(c, arena, m, 7, 0b111);
    const adv = st.pusher.sent.filter((e) => e.kind === "BeatAdvanced");
    assert.deepEqual([5, 6, 7].map((b) => adv.find((e) => e.beat === b)!.drop_cut), [0, 0, 1]);
    assert.deepEqual(emu.econ.dropLog.map((d) => [d.index, d.kind, d.beat, d.tick, d.trigger]), [[0, 2, 7, f.startTicks[7], f.startTicks[7] + 24]], "beat 7's first tick, 23-tick telegraph");
    assert.equal((await c.world(m)).body.drops, "02");
    assert.equal(st.pusher.sent.filter((e) => e.kind === "DropBought").length, 1, "reported once");
  } finally { await st.stop(); }
});

// ------------------------------------------------------------------ the emulator directly (no bridge): suppression, session keys
async function manualArena(o: { version?: "1.1" | "1.2" } = {}) {
  const auth = Keypair.generate();
  const emu = new Emulator({ authority: auth.publicKey, version: o.version ?? "1.2", vrfMs: 10, slotMs: 50, ticksPerCrank: 60 });
  const p = emu.pdas, arena = emu.setupArena(5);
  const a = emu.get(arena)!.data;
  const keys = arenaKeys(p, 5, Array.from({ length: 5 }, (_, i) => new PublicKey(a.subarray(ARENA.MAPS + 32 * i, ARENA.MAPS + 32 * i + 32))));
  const x = new ProgramIx(p, o.version ?? "1.2"), e = new EconIx(p);
  const id = Buffer.alloc(16, 7), m = p.match(id);
  const ok = async (ixs: TransactionInstruction[], signers: Keypair[] = [auth]) => { const r = await send(emu, ixs, signers); assert.ok(r.sig, `${r.code}`); return r.sig!; };
  await ok([x.createMatch(auth.publicKey, id, Buffer.alloc(32), N)]);
  await ok([x.delegateMatch(auth.publicKey, id, Keypair.generate().publicKey)]);
  await ok([x.openLobby(auth.publicKey, keys, m)]);
  await ok([e.openMarkets(auth.publicKey, keys, m)]);
  await ok([x.requestDeal(auth.publicKey, m, Keypair.generate().publicKey)]);
  await until(() => { emu.transport()("getSlot", []); return emu.get(m)!.data[MATCH.STATUS] === 2; }, 5_000, "dealt");
  await ok([x.setGate(auth.publicKey, keys, 1, 1)]); // a 1-slot decision window: the deadline passes at once
  await ok([x.joinAgent(auth.publicKey, keys, 0, Keypair.generate().publicKey, Keypair.generate().publicKey, m, Buffer.from("seat-0"))]); // W3c: a claim key needs a callsign
  await ok([cuLimit(1_400_000), x.startFinal(auth.publicKey, keys, m, [0, 1, 3])]); // final_only: finalists 0, 1, 3
  let nonce = 0;
  /** advance + crank beats until the World is in the Final's RUSH (the script: after beat 2); returns the next beat */
  const toRush = async () => {
    let beat = 0;
    for (; emu.get(keys.world)!.data[WORLD.ROUND_PHASE] !== 3 || emu.get(keys.arena)!.data[ARENA.BEAT] === 0; beat++) {
      await new Promise((r) => setTimeout(r, 60)); // past the deadline (no reveals: AUTO)
      await ok([x.advanceBeat(auth.publicKey, keys, beat)]);
      while (emu.get(keys.arena)!.data[ARENA.GATE_REACHED] !== 1) await ok([cuLimit(1_400_000), x.crank(keys, m, 6000 - (nonce++ % 500))]);
    }
    return beat;
  };
  return { emu, auth, keys, m, x, e, ok, toRush };
}

test("a drop that made the cut cannot be skipped: a crank without the DropQueue (or another account at 21) is a no-op", async () => {
  const { emu, auth, keys, m, x, e, ok, toRush } = await manualArena();
  const fan = Keypair.generate();
  emu.econ.fundChips(fan.publicKey, R(100));
  const beat = await toRush();
  await ok([e.buyDrop(fan.publicKey, fan.publicKey, keys, 1)], [fan]);
  await new Promise((r) => setTimeout(r, 60));
  await ok([x.advanceBeat(auth.publicKey, keys, beat)]);
  assert.deepEqual([emu.get(keys.arena)!.data[ARENA.DROP_CUT], emu.get(keys.arena)!.data[ARENA.DROP_NEXT]], [0, 1], "CP-07: announced at this advance");
  let n2 = 0;
  while (emu.get(keys.arena)!.data[ARENA.GATE_REACHED] !== 1) await ok([cuLimit(1_400_000), x.crank(keys, m, 5000 - (n2++ % 500))]);
  await new Promise((r) => setTimeout(r, 60));
  await ok([x.advanceBeat(auth.publicKey, keys, beat + 1)]);
  assert.equal(emu.get(keys.arena)!.data[ARENA.DROP_CUT], 1, "cut at the next advance");
  const w = () => emu.get(keys.world)!.data;
  const tick0 = w().readUInt32LE(WORLD.TICK);
  const without = x.crank(keys, m, 6000); without.keys.pop();
  await ok([cuLimit(1_400_000), without]);
  assert.deepEqual([w()[WORLD.LAST_CODE], w().readUInt32LE(WORLD.TICK), emu.econ.dropLog.length], [3, tick0, 0], "BAD_ACCOUNTS no-op, the World untouched");
  const other = x.crank(keys, m, 6000); other.keys[21] = { pubkey: new EconIx(emu.pdas).e.market(5, 0), isSigner: false, isWritable: false };
  await ok([cuLimit(1_400_000), other]);
  assert.deepEqual([w()[WORLD.LAST_CODE], w().readUInt32LE(WORLD.TICK), emu.econ.dropLog.length], [3, tick0, 0], "a Market in its place: same");
  await ok([cuLimit(1_400_000), x.crank(keys, m, 6000)]);
  assert.deepEqual(emu.econ.dropLog.map((d) => [d.index, d.kind, d.beat, d.tick]), [[0, 1, beat + 1, tick0]]);
  assert.ok(w().readUInt32LE(WORLD.TICK) > tick0);
  assert.equal(decodeDropQueue(emu.get(keys.drops)!.data).count, 1);
});

test("session keys: a SessionTokenV2 for the Arena program may sign place_bet / buy_drop for its wallet; expired / other program / other wallet refused", async () => {
  const { emu, keys, m, e, toRush } = await manualArena();
  const wallet = Keypair.generate(), sk = Keypair.generate(), now = Math.floor(Date.now() / 1000);
  emu.econ.fundChips(wallet.publicKey, R(100));
  const tok = emu.econ.putSessionToken(sk.publicKey, wallet.publicKey, now + 600);
  assert.ok((await send(emu, [e.placeBet(sk.publicKey, wallet.publicKey, keys, 0, m, 3, R(5), tok)], [sk])).sig, "session-signed bet");
  assert.equal(market(emu, 5, 0).bets[0].wallet, wallet.publicKey.toBase58(), "the bet is the wallet's, not the session key's");
  assert.equal((await send(emu, [e.placeBet(sk.publicKey, wallet.publicKey, keys, 0, m, 3, R(5))], [sk])).code, 6000, "no token: the signer must be the wallet");
  const sk2 = Keypair.generate(), expired = emu.econ.putSessionToken(sk2.publicKey, wallet.publicKey, now - 1);
  assert.equal((await send(emu, [e.placeBet(sk2.publicKey, wallet.publicKey, keys, 0, m, 3, R(5), expired)], [sk2])).code, 6027);
  const sk3 = Keypair.generate(), foreign = emu.econ.putSessionToken(sk3.publicKey, wallet.publicKey, now + 600, Keypair.generate().publicKey);
  assert.equal((await send(emu, [e.placeBet(sk3.publicKey, wallet.publicKey, keys, 0, m, 3, R(5), foreign)], [sk3])).code, 6027, "a token for another program");
  const other = Keypair.generate();
  emu.econ.fundChips(other.publicKey, R(100));
  assert.equal((await send(emu, [e.placeBet(sk.publicKey, other.publicKey, keys, 0, m, 3, R(5), tok)], [sk])).code, 6027, "a token for another wallet");
  await toRush();
  assert.ok((await send(emu, [e.buyDrop(sk.publicKey, wallet.publicKey, keys, 3, tok)], [sk])).sig, "session-signed drop (the Final's RUSH)");
  assert.equal(emu.econ.balance(wallet.publicKey), R(100 - 5 - 30));
});

// ------------------------------------------------------------------ review fixes (each failed before its fix)
test("final_only: non-finalists are out in round 3 (start_final), so FinalWinner / Champion refuse them", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], version: "1.2", walSync: false });
  try {
    const emu = st.emu!, c = new Client(st.url), who = Keypair.generate();
    emu.econ.fundChips(who.publicKey, R(100));
    const { arena, match: m } = (await c.create({ agent_mask: 0b1011, final_alive: 0b1011 })).body;
    await playBeat(c, arena, m, 0, 0b1011); // the Final's intro
    const ctx = st.bridge.matches.get(m)!, ix = new EconIx(emu.pdas);
    const b = (k: number, slot: number) => send(emu, [ix.placeBet(who.publicKey, who.publicKey, ctx.keys, k, ctx.m, slot, R(2))], [who]);
    assert.equal((await b(1, 2)).code, 6006, "slot 2 is not a finalist");
    assert.equal((await b(0, 5)).code, 6006);
    assert.ok((await b(1, 3)).sig); assert.ok((await b(0, 0)).sig);
    assert.equal(emu.get(m)!.data[MATCH.CURRENT_ROUND], 4);
  } finally { await st.stop(); }
});

test("emulator: a failed or lost transaction changes no econ state (commit nonces, lamports); place_bet: 0 chips is InsufficientChips first", async () => {
  const { emu, auth, keys, m, e } = await manualArena();
  const v = Keypair.generate().publicKey, who = Keypair.generate();
  emu.econ.fundChips(who.publicKey, R(10));
  assert.equal((await send(emu, [e.placeBet(who.publicKey, who.publicKey, keys, 0, m, 1, 0n)], [who])).code, 6029, "debit before add_bet");
  assert.equal((await send(emu, [e.placeBet(who.publicKey, who.publicKey, keys, 0, m, 1, 500_000n)], [who])).code, 6032, "then BetTooSmall");
  const r = await send(emu, [e.commitEcon(auth.publicKey, keys, [keys.drops], v), e.placeBet(auth.publicKey, who.publicKey, keys, 0, m, 1, R(1))], [auth]);
  assert.equal(r.code, 6000);
  assert.equal(emu.econ.commits.size, 0, "the commit of a failed transaction does not count");
  emu.faults.dropSends = 1;
  assert.ok((await send(emu, [e.commitEcon(auth.publicKey, keys, [keys.drops], v)], [auth])).sig);
  assert.equal(emu.econ.commits.size, 0, "a lost transaction does not count");
  assert.ok((await send(emu, [e.commitEcon(auth.publicKey, keys, [e.e.market(5, 1)], v)], [auth])).sig); // other bytes than the lost one
  assert.deepEqual([...emu.econ.commits.entries()], [[e.e.market(5, 1).toBase58(), 1]]);
});

test("emulator write_receipt: map keys (BadMap), the World's arena (BadArenaState), drops in the receipt, NO_CROWN for a bot champion", async () => {
  const { emu, auth, keys, m, x, e, ok, toRush } = await manualArena();
  const fan = Keypair.generate();
  emu.econ.fundChips(fan.publicKey, R(100));
  await toRush();
  await ok([e.buyDrop(fan.publicKey, fan.publicKey, keys, 1)], [fan]);
  emu.get(m)!.data[MATCH.STATUS] = 5; emu.get(m)!.data[MATCH.CHAMPION] = 2; // Completed; champion slot 2 = a bot seat (slot 0 is the agent)
  for (let k = 0; k < 5; k++) await ok([e.settle(auth.publicKey, keys, k, m, [])]);
  const bad = e.writeReceipt(auth.publicKey, keys, m); bad.keys[1 + 4 + 5] = { pubkey: Keypair.generate().publicKey, isSigner: false, isWritable: false };
  assert.equal((await send(emu, [bad], [auth])).code, 6021);
  const world = e.writeReceipt(auth.publicKey, keys, m); world.keys[1 + 2] = { pubkey: e.e.market(5, 0), isSigner: false, isWritable: false };
  assert.equal((await send(emu, [world], [auth])).code, 6025);
  await ok([e.writeReceipt(auth.publicKey, keys, m)]);
  const d = emu.get(m)!.data;
  assert.deepEqual([d[295] & 1, d[295] & 16, d[303], d.readBigUInt64LE(304)], [1, 16, 1, R(50)]);
  void x;
});

test("econ commits are a WAL'd step: failing commits hold the arena's next open_markets; a restart resumes them until done", async () => {
  const dir = tmp(), auth = Keypair.generate();
  const emu = new Emulator({ authority: auth.publicKey, version: "1.2", ...fast });
  emu.setupArena(5);
  let st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, authority: auth, arenaIds: [5], version: "1.2", walSync: false });
  let stopped = false;
  try {
    const c = new Client(st.url);
    emu.faults.failIx.set("p6:16", { n: 1_000_000, code: 6005 });
    const { match: m } = (await c.create({ agent_mask: 1 })).body;
    assert.equal((await c.job("POST", `/v1/matches/${m}/abort`, { reason: "t" }, `abort:${m}`)).status, 200);
    await until(() => st.bridge.d.wal.matches.get(m)?.state === "aborted", 15_000, "aborted");
    await new Promise((r) => setTimeout(r, 400));
    assert.deepEqual([!!st.bridge.d.wal.matches.get(m)!.econPending, !!st.bridge.d.wal.matches.get(m)!.econDone], [true, false]);
    const opens = () => emu.landedIx.filter((t) => !t.err && t.names.includes("econ:6")).length;
    const next = st.bridge.create("create:after", { agent_mask: 1 }).catch((err) => err);
    await new Promise((r) => setTimeout(r, 1_200));
    assert.equal(opens(), 1, "the next match's open_markets waits for the previous match's commits");
    await st.stop(); stopped = true; await next;
    emu.faults.failIx.delete("p6:16");
    st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, authority: auth, arenaIds: [5], version: "1.2", walSync: false });
    stopped = false;
    await until(() => !!st.bridge.d.wal.matches.get(m)?.econDone, 15_000, "econ resumed after the restart");
    assert.equal(emu.econ.commits.size, 6);
    assert.ok(st.pusher.sent.some((ev) => ev.kind === "EconCommitted"));
    await until(() => opens() === 2, 15_000, "the resumed create opens its markets after the commits");
    const iCommit = emu.landedIx.findIndex((t) => !t.err && t.names.includes("p6:16")), iOpen = emu.landedIx.map((t) => !t.err && t.names.includes("econ:6")).lastIndexOf(true);
    assert.ok(iCommit >= 0 && iCommit < iOpen);
  } finally { if (!stopped) await st.stop(); }
});

test("top-up and commits are idempotent from the WAL: a second pass re-sends neither", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], version: "1.2", walSync: false });
  try {
    const emu = st.emu!, c = new Client(st.url);
    const dqKey = emu.pdas.drops(emu.pdas.arena(5)).toBase58();
    emu.lamports.set(dqKey, rentExempt(DQ.LEN) + 1_000_000);
    emu.lamports.set(st.bridge.d.baseLane.payer.publicKey.toBase58(), 5_000_000_000);
    const { match: m } = (await c.create({ agent_mask: 1 })).body;
    await c.job("POST", `/v1/matches/${m}/abort`, { reason: "t" }, `abort:${m}`);
    await until(() => !!st.bridge.d.wal.matches.get(m)?.econDone, 15_000, "econ done");
    const count = (n: string) => emu.landedIx.filter((t) => !t.err && t.names.includes(n)).length;
    assert.deepEqual([count("topup"), count("p6:16")], [1, 6]);
    emu.lamports.set(dqKey, rentExempt(DQ.LEN) + 1_000_000); // as if the transfer had not reached the rollup yet
    await st.bridge.crowd.afterFinal(st.bridge.matches.get(m)!);
    assert.deepEqual([count("topup"), count("p6:16")], [1, 6], "the landed top-up and commits are taken from the WAL");
  } finally { await st.stop(); }
});

test("MarketsSettled lists every settle signature of the match in the WAL (also those before a restart)", async () => {
  const st = await startEmulated({ dataDir: tmp(), token: TOKEN, emu: fast, arenaIds: [5], version: "1.2", walSync: false });
  try {
    const c = new Client(st.url);
    const { match: m } = (await c.create({ agent_mask: 1 })).body;
    st.bridge.d.wal.sig(`life:${m}:settle:0:9:0`, "EarlierRunSettleSignature1111111111111111111111", "settle:0:9:0"); // a run before a restart
    await c.job("POST", `/v1/matches/${m}/abort`, { reason: "t" }, `abort:${m}`);
    await until(() => kinds(st).includes("MarketsSettled"), 15_000, "MarketsSettled");
    const txs = st.pusher.sent.find((e) => e.kind === "MarketsSettled")!.txs as string[];
    assert.ok(txs.includes("EarlierRunSettleSignature1111111111111111111111"));
    assert.equal(txs.length, 1 + st.emu!.landedIx.filter((t) => !t.err && t.names.includes("econ:8")).length);
  } finally { await st.stop(); }
});
