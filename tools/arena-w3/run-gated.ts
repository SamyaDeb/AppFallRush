// Arena W3 R4: the gated driver on the local MagicBlock stack (A3 §7 "before devnet" step 3). Plays MATCHES full
// gated 12-agent League matches on the Arena program (FR_PROGRAM=arena, the keeper's program switch):
//   create_match + delegate_match (Solana) → open_lobby → request_deal (VRF) → set_gate → join_agent ×12 →
//   start_sim → per beat: commit → reveal → advance_beat → cranks to the gate (ladder 6000 → 4500 → 2250 → 1000) …
//   → DONE → end_sim → finalize_match (the Match back on Solana).
// Batching (interface v1.2 §5, the one rule): 5 commit_intent per tx with a separate fee payer (the keeper wallet;
// seats hold no SOL), up to 12 reveal_intent per tx, advance_beat alone in its tx.
// Intents: random from a seeded RNG (~20 % AUTO, the rest from the intent table, the round's mode learned from what the
// program applies; some invalid → AUTO); one RUSH beat in eight a seat withholds its reveal (→ deadline → AUTO).
// Records every gate's World from the chain as a W3PV1 dump (programs/target/w3-preview/<run>-m<i>.bin) for the
// offline replay (scripts/w3-preview-check.sh: the W2 preview engine must produce the chain World at every gate).
// A tick no crank can finish (every budget stuck, interface §11) = a stuck match: abort_match + abort_arena, logged.
//   bash scripts/w3-local.sh 'ARENA=5 PARTS=1 node --import tsx tools/keeper/setup.ts && node --import tsx tools/arena-w3/run-gated.ts'
// Env: MATCHES (3), ARENA (5), SEED (1), WINDOW_MS (0 = 10 s), CRANK_GAP_MS (12), STUCK_MS (400), DEAD_MS (15000).
import { PublicKey, Keypair, Transaction, TransactionInstruction } from "@solana/web3.js";
import { createHash, randomBytes } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { NET, base, er, wallet, pb, pe, pda, sendBase, sendEr, ROOT, PROGRAM_ID, FR_PROGRAM, N, sleep, cu, EP } from "../keeper/lib.ts";
import { setupEcon, writeReceipt, mintRewards, epda, MARKETS } from "../keeper/econ.ts";

if (FR_PROGRAM !== "arena" || NET !== "local") throw new Error("run-gated: FR_PROGRAM=arena and P2_NET=local only (no devnet without Akash's OK)");
const MATCHES = Number(process.env.MATCHES ?? 3);
const ARENA = Number(process.env.ARENA ?? 5);
const WINDOW_MS = Number(process.env.WINDOW_MS ?? 0); // 0 = the program default (10 s)
const CRANK_GAP_MS = Number(process.env.CRANK_GAP_MS ?? 12);
const STUCK_MS = Number(process.env.STUCK_MS ?? 400);
const DEAD_MS = Number(process.env.DEAD_MS ?? 15_000);
const RUN = process.env.RUN ?? `local-${new Date().toISOString().replace(/[:.]/g, "-")}`;
const BUDGETS = [6000, 4500, 2250, 1000];
const COMMITS_PER_TX = Number(process.env.COMMITS_PER_TX ?? 5);

// interface v1.1 §2 offsets (crates/rush-core-sbf-check/tests/gated.rs)
const GATE = 1432, G_REACHED = GATE + 1, G_BEAT = GATE + 4, G_DEADLINE = GATE + 16, G_ELIG = GATE + 28, G_DROP_CUT = GATE + 34, G_INTENTS = GATE + 36;
const W_TICK = 128, W_LEN = 132, W_PART = 136, W_PHASE = 138, W_ROUND = 139, W_LAST_CODE = 141, W_ROUND_PHASE = 199, W_WORLD = 208;
const DONE = 11, RUSH = 3;
const DOMAIN = Buffer.from("fallrush-arena-intent-v1");

// ------------------------------------------------------------------ raw instructions (as gated.rs)
const disc = (n: string) => createHash("sha256").update(`global:${n}`).digest().subarray(0, 8);
const Wm = (pubkey: PublicKey) => ({ pubkey, isSigner: false, isWritable: true });
const Ro = (pubkey: PublicKey) => ({ pubkey, isSigner: false, isWritable: false });
const Sg = (pubkey: PublicKey) => ({ pubkey, isSigner: true, isWritable: false });
const u32 = (v: number) => { const b = Buffer.alloc(4); b.writeUInt32LE(v >>> 0); return b; };
const ix = (name: string, keys: any[], ...data: Buffer[]) => new TransactionInstruction({ programId: PROGRAM_ID, keys, data: Buffer.concat([disc(name), ...data]) });
const sha = (...p: Buffer[]) => { const h = createHash("sha256"); for (const x of p) h.update(x); return h.digest(); };

// ------------------------------------------------------------------ seeded RNG + intents
let rs = (Number(process.env.SEED ?? 1) * 0x9e3779b1) >>> 0;
const rnd = () => { rs = (rs + 0x6d2b79f5) >>> 0; let t = rs; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (lo: number, hi: number) => lo + Math.floor(rnd() * (hi - lo + 1));
// (code, lo, hi): lo -2 = rival slot, -1 = no arg (rush-core bots::intent SCHED)
const SCHED: [number, number, number][] = [[1, 0, 3], [2, -2, -2], [3, -2, -2], [4, -1, -1], [5, -1, -1], [10, 0, 1], [11, -1, -1], [12, -1, -1], [13, -2, -2],
  [20, -1, -1], [21, 0, 2], [22, -2, -2], [23, -1, -1], [30, 0, 8], [31, -1, -1], [32, -2, -2], [33, 0, 1], [34, -2, -2]];
const modeOf = (c: number) => (c >= 1 && c <= 5 ? 1 : c >= 10 && c <= 13 ? 2 : c >= 20 && c <= 23 ? 3 : c >= 30 && c <= 34 ? 4 : 0);
function pick(slot: number, mode: number): [number, number] {
  if (rnd() < 0.2) return [0, -1];
  const pool = SCHED.filter(([c]) => mode === 0 || modeOf(c) === mode);
  const [c, lo, hi] = pool[ri(0, pool.length - 1)];
  if (lo === -2) { let t = ri(0, N - 2); if (t >= slot) t++; return [c, t]; }
  return [c, lo < 0 ? -1 : ri(lo, hi)];
}

// ------------------------------------------------------------------ chain reads
const arena = pda.arena(ARENA);
const world = pda.world(arena);
const evlog = pda.evlog(arena);
const inputs = Array.from({ length: N }, (_, s) => pda.input(arena, s));
const cfg = pda.config();
async function accs(): Promise<{ a: Buffer; w: Buffer }> {
  for (;;) {
    try {
      const [a, w] = await er.getMultipleAccountsInfo([arena, world], "processed");
      if (a && w) return { a: a.data as Buffer, w: w.data as Buffer };
    } catch {}
    await sleep(50);
  }
}
const worldBytes = (w: Buffer) => w.subarray(W_WORLD, W_WORLD + w.readUInt32LE(W_LEN));

/** One rollup transaction, confirmed; throws on error. */
async function er1(ixs: TransactionInstruction[], signers: Keypair[], what: string, units = 400_000) {
  const r = await sendEr([cu(units), ...ixs], [wallet, ...signers], what, 10);
  if (r.err) throw new Error(`${what}: ${r.err}`);
  return r;
}

// ------------------------------------------------------------------ the crank (pipelined, adaptive budget)
type CrankSt = { sent: number; down: number; levelMax: number; sigs: string[] };
let crankIxs: TransactionInstruction[] = [];
async function crankToGate(prevBeat: number, st: CrankSt): Promise<"gate" | "stuck"> {
  let level = 0, levelAt = Date.now(), nonce = 0;
  let { a, w } = await accs();
  let prog = `${w.readUInt32LE(W_TICK)}:${w[W_PART]}`, progAt = Date.now();
  let bh = (await er.getLatestBlockhash("processed")).blockhash, bhAt = Date.now();
  let lastSend = 0, lastPoll = 0;
  for (;;) {
    const now = Date.now();
    if (now - bhAt > 1500) { er.getLatestBlockhash("processed").then((x) => { bh = x.blockhash; }).catch(() => {}); bhAt = now; }
    if (now - lastSend >= CRANK_GAP_MS) {
      lastSend = now;
      const tx = new Transaction().add(cu(1_400_000 - (nonce++ % 4096)), crankIxs[level]);
      tx.feePayer = wallet.publicKey; tx.recentBlockhash = bh; tx.sign(wallet);
      er.sendRawTransaction(tx.serialize(), { skipPreflight: true, maxRetries: 0 }).then((s) => { if (st.sigs.length < 4000 && st.sent % 25 === 0) st.sigs.push(s); }).catch(() => {});
      st.sent++;
    }
    if (now - lastPoll >= 25) {
      lastPoll = now;
      ({ a, w } = await accs());
      if (a[G_REACHED] === 1 && a.readUInt32LE(G_BEAT) !== prevBeat && w[W_PART] === 0) return "gate";
      const p = `${w.readUInt32LE(W_TICK)}:${w[W_PART]}`;
      if (p !== prog) { prog = p; progAt = Date.now(); if (level > 0 && Date.now() - levelAt > 1000) { level = 0; levelAt = Date.now(); } }
      else if (Date.now() - progAt > STUCK_MS * (level + 1) && level < 3) { level++; levelAt = Date.now(); progAt = Date.now(); st.down++; st.levelMax = Math.max(st.levelMax, level); }
      else if (level === 3 && Date.now() - progAt > DEAD_MS) return "stuck";
    }
    await sleep(2);
  }
}

// ------------------------------------------------------------------ setup once
const arenaAcc: any = await pe.account.arena.fetch(arena);
const maps: PublicKey[] = arenaAcc.maps;
// W3c (interface v1.2 §12, review M2/M3): the arena's econ accounts (DropQueue + 5 Markets) must exist for the gated
// start and the receipt; idempotent (creates + delegates what is missing, funds the treasury)
console.log("econ setup:", JSON.stringify(await setupEcon(ARENA)));
const econMetas = [Ro(epda.drops(arena)), ...Array.from({ length: MARKETS }, (_, k) => Ro(epda.market(ARENA, k)))];
const dq = PublicKey.findProgramAddressSync([Buffer.from("drops"), arena.toBuffer()], PROGRAM_ID)[0];
// interface v1.2: World / EventLog / Match writable (P3), the DropQueue at index 21 (P1)
const tickMetas = [Wm(arena), Wm(world), Wm(evlog), null as any, ...maps.map(Ro), ...inputs.map(Ro), Ro(dq)];
const outDir = join(ROOT, "programs/target/w3-preview");
const proofDir = join(ROOT, "docs/proof/a3/local");
mkdirSync(outDir, { recursive: true });
mkdirSync(proofDir, { recursive: true });
const summary: any[] = [];
console.log(`run ${RUN}: arena ${ARENA} ${arena.toBase58()} program ${PROGRAM_ID.toBase58()} maps ${maps.length}`);

for (let mi = 1; mi <= MATCHES; mi++) {
  const t0 = Date.now();
  const matchId = randomBytes(16);
  const m = pda.match(matchId);
  tickMetas[3] = Wm(m);
  crankIxs = BUDGETS.map((b) => ix("crank", tickMetas, u32(b)));
  console.log(`== match ${mi}/${MATCHES} ${m.toBase58()}`);
  await sendBase([await pb.methods.createMatch([...matchId], [...randomBytes(32)], N).accountsPartial({ authority: wallet.publicKey }).instruction()], [wallet], "create_match");
  for (let i = 0; i < 60; i++) { const ai = await base.getAccountInfo(m).catch(() => null); if (ai && ai.owner.equals(PROGRAM_ID)) break; await sleep(500); }
  await sendBase([await pb.methods.delegateMatch([...matchId]).accountsPartial({ authority: wallet.publicKey, matchAccount: m }).remainingAccounts([Ro(EP.validator)]).instruction()], [wallet], "delegate_match");
  const ol = await sendEr([await pe.methods.openLobby(m).accountsPartial({ authority: wallet.publicKey, arena, world }).remainingAccounts(inputs.map(Wm)).instruction()], [wallet], "open_lobby", 40);
  if (ol.err) throw new Error(`open_lobby: ${ol.err}`);
  await er1([await pe.methods.requestDeal().accountsPartial({ authority: wallet.publicKey, matchAccount: m, oracleQueue: EP.vrfQueue }).instruction()], [], "request_deal");
  const tDeal = Date.now();
  let seed = Buffer.alloc(32);
  for (;;) {
    const md: any = await pe.account.match.fetch(m).catch(() => null);
    if (md && Object.keys(md.status)[0] === "dealt") { seed = Buffer.from(md.vrfSeed); break; }
    if (Date.now() - tDeal > 60_000) throw new Error("VRF callback timeout");
    await sleep(300);
  }
  await er1([ix("set_gate", [Sg(wallet.publicKey), Wm(arena)], Buffer.from([1]), u32(WINDOW_MS))], [], "set_gate");
  const seats = Array.from({ length: N }, () => Keypair.generate());
  for (let s = 0; s < N; s += 4) {
    // v1.2-W3c: join_agent(slot, wallet = the agent's claim key, callsign) + the lobby's Match (last); a claim key
    // needs a callsign. Here throwaway claim keys (this local driver claims nothing) and callsigns agent-<slot>.
    const cs = (j: number) => { const b = Buffer.alloc(32); b.write(`agent-${s + j}`); return b; };
    await er1(seats.slice(s, s + 4).map((k, j) => ix("join_agent", [Sg(wallet.publicKey), Wm(arena), Wm(inputs[s + j]), Ro(k.publicKey), Ro(PROGRAM_ID), Wm(m)], Buffer.from([s + j]), Keypair.generate().publicKey.toBuffer(), cs(j))), [], "join_agent");
  }
  const mask = (1 << N) - 1;
  await er1([await pe.methods.startSim().accountsPartial({ authority: wallet.publicKey, arena, world, matchAccount: m, lobbyMap: maps[4] }).remainingAccounts(econMetas).instruction()], [], "start_sim", 1_400_000);
  // dump header + start World
  const dump: Buffer[] = [Buffer.from("W3PV1\0\0\0"), seed, Buffer.from([mask & 0xff, mask >> 8, 0, 0])];
  const wb = (b: Buffer) => { dump.push(u32(b.length), Buffer.from(b)); };
  let { a, w } = await accs();
  wb(worldBytes(w));
  const slot0 = await er.getSlot("processed"), tSlot0 = Date.now();
  const st: CrankSt = { sent: 0, down: 0, levelMax: 0, sigs: [] };
  const r = { beats: 0, rush: 0, commitTx: 0, revealTx: 0, advanceTx: 0, set: 0, auto: 0, skips: 0, late: 0, beatMs: [] as number[] };
  const roundMode: Record<number, number> = { 4: 4 };
  let outcome = "done";
  let prevBeat = -1;
  for (;;) {
    // at the gate (start: the first beat's gate is open at start_sim)
    ({ a, w } = await accs());
    if (r.beats > 0) wb(worldBytes(w));
    if (w[W_PHASE] >= DONE) break;
    const tb = Date.now();
    const b = a.readUInt32LE(G_BEAT), elig = a.readUInt16LE(G_ELIG), round = w[W_ROUND];
    const rush = w[W_ROUND_PHASE] === RUSH;
    if (rush && elig) {
      r.rush++;
      const slots = [...Array(N).keys()].filter((s) => (elig >> s) & 1);
      const picks = slots.map((s) => pick(s, roundMode[round] ?? 0));
      const salts = slots.map(() => randomBytes(16));
      const skip = rnd() < 1 / 8 ? slots[ri(0, slots.length - 1)] : -1;
      const late = new Set<number>();
      const commitIx = (k: number) => {
        const s = slots[k], [code, arg] = picks[k];
        const c = sha(DOMAIN, arena.toBuffer(), m.toBuffer(), Buffer.from([s]), u32(b), Buffer.from([code, arg & 0xff]), salts[k]);
        return ix("commit_intent", [Sg(seats[s].publicKey), Wm(arena), Wm(inputs[s]), Ro(PROGRAM_ID)], Buffer.from([s]), u32(b), c);
      };
      // interface v1.2 §5: 5 commits per tx with a separate fee payer (the keeper wallet; seat keys hold no SOL);
      // no compute-budget instruction (7.5k CU each)
      for (let k = 0; k < slots.length; k += COMMITS_PER_TX) {
        const ks = [...Array(Math.min(COMMITS_PER_TX, slots.length - k)).keys()].map((j) => k + j);
        const rr = await sendEr(ks.map(commitIx), [wallet, ...ks.map((j) => seats[slots[j]])], "commit", 10);
        // a commit after the deadline (CommitClosed 6105) is the real rule: those seats play AUTO this beat
        if (rr.err && /"Custom":6105/.test(rr.err)) { ks.forEach((j) => late.add(slots[j])); r.late += ks.length; }
        else if (rr.err) throw new Error(`commit: ${rr.err}`);
        r.commitTx++;
      }
      const rv = [...slots.keys()].filter((k) => slots[k] !== skip && !late.has(slots[k])).map((k) => ix("reveal_intent", [Sg(wallet.publicKey), Wm(arena), Wm(inputs[slots[k]])],
        Buffer.from([slots[k]]), u32(b), Buffer.from([picks[k][0], picks[k][1] & 0xff]), salts[k]));
      if (rv.length) { await er1(rv, [], "reveal", 400_000); r.revealTx++; }
      if (skip >= 0) {
        r.skips++;
        const dl = Number(a.readBigUInt64LE(G_DEADLINE));
        while ((await er.getSlot("processed")) < dl) await sleep(50);
      }
    }
    await er1([ix("advance_beat", [Sg(wallet.publicKey), Wm(arena), Ro(world), ...maps.map(Ro), ...inputs.map(Ro), Ro(dq)], u32(b))], [], "advance_beat", 400_000); // v1.2 P2: DropQueue PDA required
    r.advanceTx++;
    ({ a } = await accs());
    const applied = a.subarray(G_INTENTS, G_INTENTS + 24);
    for (let s = 0; s < N; s++) {
      const c = applied[2 * s];
      if (c !== 0) { r.set++; if (!roundMode[round]) roundMode[round] = modeOf(c); }
    }
    if (rush) r.auto += [...Array(N).keys()].filter((s) => (elig >> s) & 1 && applied[2 * s] === 0).length;
    dump.push(u32(w.readUInt32LE(W_TICK)), Buffer.from(applied), Buffer.from([a[G_DROP_CUT], 0]));
    prevBeat = b;
    const res = await crankToGate(prevBeat, st);
    r.beats++;
    r.beatMs.push(Date.now() - tb);
    if (res === "stuck") {
      ({ w } = await accs());
      outcome = `stuck at tick ${w.readUInt32LE(W_TICK)} part ${w[W_PART]}`;
      console.log(`  STUCK: every budget out of CU for ${DEAD_MS} ms at tick ${w.readUInt32LE(W_TICK)}: abort (interface §11)`);
      await er1([ix("abort_match", [Sg(wallet.publicKey), Ro(cfg), Wm(m)], Buffer.from([1]))], [], "abort_match").catch((e) => console.log(`  abort_match: ${e}`));
      await er1([ix("abort_arena", [Sg(wallet.publicKey), Wm(arena), Ro(world)])], [], "abort_arena").catch((e) => console.log(`  abort_arena: ${e}`));
      dump.pop(); dump.pop(); dump.pop(); // the beat that never reached its gate
      break;
    }
    if (r.beats % 20 === 0) console.log(`  beat ${r.beats} tick ${w.readUInt32LE(W_TICK)} round ${w[W_ROUND]} cranks sent ${st.sent} budget drops ${st.down}`);
  }
  ({ a, w } = await accs());
  const slot1 = await er.getSlot("processed"), tSlot1 = Date.now();
  const wallS = (Date.now() - t0) / 1000, ticks = w.readUInt32LE(W_TICK);
  // after DONE: a crank is a gated no-op, then end_sim + finalize (the Match back on Solana)
  let onSolana: any = null;
  if (outcome === "done") {
    await er1([ix("end_sim", [Sg(wallet.publicKey), Wm(arena), Ro(world)])], [], "end_sim");
    await sleep(1000);
    // W3c (review M3): a Completed gated match finalizes only with its receipt (markets of this match: none opened
    // here, so nothing to settle); the receipt owes the agent champion's Crown to the vault, which the finalize's
    // Magic Action mints (item 13), with the keeper's mint_rewards retry (what = 13) as the fallback
    const rcpt = await writeReceipt(ARENA, m, maps);
    if (rcpt.err) throw new Error(`write_receipt: ${rcpt.err} (a Completed gated match cannot finalize without it)`);
    const fin = await sendEr([await pe.methods.finalizeMatchAction().accountsPartial({ authority: wallet.publicKey, matchAccount: m }).instruction()], [wallet], "finalize_match_action", 10);
    const tf = Date.now();
    for (; !fin.err && Date.now() - tf < 60_000;) {
      const i = await base.getAccountInfo(m).catch(() => null);
      if (i && i.owner.equals(PROGRAM_ID)) { const mb: any = await pb.account.match.fetch(m); onSolana = { status: Object.keys(mb.status)[0], champion: mb.championSlot, round: mb.currentRound }; break; }
      await sleep(1000);
    }
    if (fin.err) onSolana = { err: fin.err };
    else if (onSolana) onSolana.rewards = await mintRewards(m);
  }
  // CU of a sample of landed cranks
  const cus: number[] = [];
  for (const s of st.sigs.slice(0, 200)) {
    const t = await er.getTransaction(s, { commitment: "confirmed", maxSupportedTransactionVersion: 0 }).catch(() => null);
    if (t?.meta && !t.meta.err && t.meta.computeUnitsConsumed != null) cus.push(t.meta.computeUnitsConsumed);
  }
  const f = join(outDir, `${RUN}-m${mi}.bin`);
  writeFileSync(f, Buffer.concat(dump));
  const bm = [...r.beatMs].sort((x, y) => x - y);
  const res = {
    match: mi, matchPda: m.toBase58(), outcome, seed: seed.toString("hex"), ticks, phase: w[W_PHASE], lastCode: w[W_LAST_CODE], beats: r.beats, rush: r.rush,
    intentsApplied: r.set, auto: r.auto, withheldReveals: r.skips, lateCommits: r.late, tx: { commit: r.commitTx, reveal: r.revealTx, advance: r.advanceTx, cranksSent: st.sent, budgetDrops: st.down, lowestBudget: BUDGETS[st.levelMax] },
    crankCu: cus.length ? { n: cus.length, max: Math.max(...cus), avg: Math.round(cus.reduce((x, y) => x + y, 0) / cus.length) } : null,
    beatMs: { p50: bm[Math.floor(bm.length / 2)], p95: bm[Math.floor(bm.length * 0.95)], max: bm[bm.length - 1] },
    wallS, gameS: ticks / 30, slotMs: (tSlot1 - tSlot0) / Math.max(1, slot1 - slot0), onSolana, dump: f.replace(ROOT, ""),
  };
  console.log(JSON.stringify(res));
  summary.push(res);
}
writeFileSync(join(proofDir, `${RUN}.json`), JSON.stringify({ run: RUN, arena: ARENA, program: PROGRAM_ID.toBase58(), window_ms: WINDOW_MS, matches: summary }, null, 1));
console.log(`run ${RUN}: ${summary.filter((s) => s.outcome === "done").length}/${summary.length} reached DONE`);
process.exit(0);
