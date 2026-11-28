// A12 lobby host: opens a realtime lobby on ONE arena (devnet: arena 1) only when a phone is waiting for one, then runs
// that match to the end with the P2 runner (tools/keeper/run.ts MODE=slice: create + delegate the Match → open_lobby →
// VRF deal → wait for the phones (HUMANS / WAIT_HUMANS_S) → start_sim → timed task → end_sim → finalize), so the arena
// is DONE again. Empty seats are bots (the program plays every seat no phone took). Idle = no transaction at all: the
// host only polls the relay's loopback /status (waitingLobby) until a phone waits.
//
// Caps (tools/keeper/host-policy.ts, unit-tested): one match at a time, HOST_DAILY_CAP attempts per UTC day (default 6,
// persisted in HOST_STATE_DIR), no open below HOST_MIN_BALANCE_SOL of game authority balance (default 0.03), a backoff
// after a failure and a stop after HOST_MAX_FAILS failures in a row. Devnet: arena 1 and the Arena program only.
// The relay holds no keys (MD-04); this process holds the game authority by PATH (GAME_AUTHORITY_KEYPAIR) and never
// prints a key or the RPC URL (logs are redacted).
//
//   HOST_ENABLE=1 FR_PROGRAM=arena P2_NET=devnet ARENA=1 GAME_AUTHORITY_KEYPAIR=/etc/arena/keys/game-authority.json \
//     node --experimental-strip-types --no-warnings tools/keeper/host.ts
// Env: HOST_ENABLE (must be 1, else the host idles disabled) · RELAY_STATUS_URL (http://127.0.0.1:8788/status) · HOST_POLL_MS (2000) · HOST_DEMAND_POLLS (2) ·
//      HOST_DAILY_CAP (6) · HOST_MIN_BALANCE_SOL (0.03) · HOST_MAX_FAILS (3) · HOST_FAIL_BACKOFF_S (120) ·
//      HOST_WAIT_HUMANS_S (30: how long the lobby waits for the phones after the deal) · HOST_MATCH_TIMEOUT_S (1500) ·
//      HOST_STATE_DIR (tools/keeper/.host-state) · HOST_KEEP_RUNS (8) · HOST_STATUS_PORT (8792, 127.0.0.1; 0 = off) ·
//      passed to run.ts when set: INTERVAL_MS, LEAD, STALL_MS, RPC_TIMEOUT_MS, SOLANA_RPC_URL.
//      Test knobs: HOST_EXIT_AFTER (exit after N match attempts), HOST_IDLE_EXIT_S (exit after this long with none).
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdirSync, readFileSync, writeFileSync, renameSync, readdirSync, rmSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import * as H from "./host-policy.ts";

const HERE = dirname(fileURLToPath(import.meta.url));
const env = process.env;
const RPC_SECRET = env.SOLANA_RPC_URL;
const say = (s: string) => console.log(H.redact(`[host] ${new Date().toISOString()} ${s}`, [RPC_SECRET]));
const die = (s: string): never => { say(`refused: ${s}`); process.exit(2); };

// ---- status (loopback only; no keys, no URLs)
const STATUS_PORT = Number(env.HOST_STATUS_PORT ?? 8792);
let view: any = { state: "starting" };
if (STATUS_PORT > 0) {
  createServer((req, res) => {
    if (req.url === "/status" || req.url === "/healthz") { res.writeHead(200, { "content-type": "application/json" }); res.end(JSON.stringify(view)); return; }
    res.writeHead(404); res.end();
  }).listen(STATUS_PORT, "127.0.0.1");
}
// the off switch: without HOST_ENABLE=1 the host reads no key, no RPC, and opens nothing (a deploy with an empty
// /etc/arena/host.env starts it disabled)
if (env.HOST_ENABLE !== "1") {
  view = { state: "disabled", why: "HOST_ENABLE is not 1" };
  say("disabled (HOST_ENABLE is not 1): no key read, no RPC, no lobby; set HOST_ENABLE=1 to run");
  await new Promise(() => {});
}
if (env.FR_PROGRAM !== "arena") die("FR_PROGRAM=arena is required (the lobby host never runs on another program)");
const cfg = H.cfgFromEnv(env);
if (typeof cfg === "string") die(cfg);
const C = cfg as H.HostCfg;
const ARENA = Number(env.ARENA ?? 1);
{ // before any key is read: the net / arena / RPC (lib.ts's own defaults: P2_NET unset = local)
  const why = H.guardTarget({ net: env.P2_NET || "local", arena: ARENA, programId: H.ARENA_PROGRAM, rpcUrl: RPC_SECRET });
  if (why) die(why);
}
// lib.ts loads the game authority key (by path) and the Arena IDL: only after the env checks
const L = await import("./lib.ts");
{
  const why = H.guardTarget({ net: L.NET, arena: ARENA, programId: L.PROGRAM_ID.toBase58(), rpcUrl: RPC_SECRET });
  if (why) die(why);
}
const RELAY = env.RELAY_STATUS_URL || "http://127.0.0.1:8788/status";
const POLL_MS = Math.max(250, Number(env.HOST_POLL_MS ?? 2000));
const WAIT_HUMANS_S = Number(env.HOST_WAIT_HUMANS_S ?? 30);
const MATCH_TIMEOUT_MS = Number(env.HOST_MATCH_TIMEOUT_S ?? 1500) * 1000;
const STATE_DIR = env.HOST_STATE_DIR || join(HERE, ".host-state");
const KEEP_RUNS = Number(env.HOST_KEEP_RUNS ?? 8);
const EXIT_AFTER = env.HOST_EXIT_AFTER ? Number(env.HOST_EXIT_AFTER) : 0;
const IDLE_EXIT_MS = env.HOST_IDLE_EXIT_S ? Number(env.HOST_IDLE_EXIT_S) * 1000 : 0;
const OUT = join(STATE_DIR, "p2");
const STATE_FILE = join(STATE_DIR, "host-state.json");
mkdirSync(join(OUT, "runs"), { recursive: true });

const arenaPk = L.pda.arena(ARENA);
const authority = L.wallet.publicKey;
const readState = (): H.HostState => { try { return H.today(JSON.parse(readFileSync(STATE_FILE, "utf8")), Date.now()); } catch { return H.today(null, Date.now()); } };
const writeState = (s: H.HostState) => { const t = STATE_FILE + ".tmp"; writeFileSync(t, JSON.stringify(s)); renameSync(t, STATE_FILE); };

async function demand(): Promise<number | null> {
  try {
    const r = await fetch(RELAY, { signal: AbortSignal.timeout(3000) });
    return r.ok ? H.demandOf(await r.json()) : null;
  } catch { return null; }
}
async function arenaNow(): Promise<{ status: number | null; gate: number | null }> {
  try { const a = await L.er.getAccountInfo(arenaPk, "processed"); return H.arenaView(a ? new Uint8Array(a.data) : null); } catch { return { status: null, gate: null }; }
}
async function balance(): Promise<number | null> { try { return await L.base.getBalance(authority, "confirmed"); } catch { return null; } }

/** An arena our own run left in LOBBY / RUNNING (crash, timeout, VRF failure): stop it and mark it DONE again, so the
 * next phone gets a clean lobby. Rollup transactions only (no SOL on devnet: the rollup charges no fee). */
async function recover(why: string) {
  const a: any = await L.pe.account.arena.fetch(arenaPk).catch(() => null);
  if (!a || (a.status !== H.STATUS.lobby && a.status !== H.STATUS.running)) return;
  if ((await arenaNow()).gate !== 0) { say(`recover (${why}): arena ${ARENA} is gated or unreadable: left alone`); return; }
  say(`recover (${why}): arena ${ARENA} status ${a.status} → abort + end_sim`);
  const world = L.pda.world(arenaPk);
  if (a.status === H.STATUS.running) {
    await L.sendEr([await L.pe.methods.cancelTicks(a.taskId).accountsPartial({ payer: authority }).remainingAccounts([{ pubkey: L.MAGIC_CONTEXT, isSigner: false, isWritable: true }]).instruction()], [L.wallet], "cancel_ticks", 2).catch(() => {});
    const r = await L.sendEr([await L.pe.methods.abortArena().accountsPartial({ authority, arena: arenaPk, world }).instruction()], [L.wallet], "abort_arena", 5);
    if (r.err) say(`recover: abort_arena ${r.err.slice(0, 160)}`);
  }
  const r = await L.sendEr([await L.pe.methods.endSim().accountsPartial({ authority, arena: arenaPk, world }).instruction()], [L.wallet], "end_sim", 5);
  say(`recover: end_sim ${r.err ? r.err.slice(0, 160) : "ok"}; arena status now ${(await arenaNow()).status}`);
}

let running: { run: string; humans: number; startedAt: number } | null = null;
/** One match through the P2 runner (a child process: run.ts is the proven script, unchanged in flow). */
function runMatch(humans: number, run: string): Promise<{ ok: boolean; line: string }> {
  const pass = ["P2_NET", "GAME_AUTHORITY_KEYPAIR", "SOLANA_RPC_URL", "INTERVAL_MS", "LEAD", "STALL_MS", "RPC_TIMEOUT_MS", "PATH", "HOME", "TMPDIR"];
  const childEnv: Record<string, string> = { FR_PROGRAM: "arena", ARENA: String(ARENA), MATCHES: "1", MODE: "slice", ECON: "0", HUMANS: String(humans), WAIT_HUMANS_S: String(WAIT_HUMANS_S), RUN: run, P2_OUT: OUT };
  for (const k of pass) if (env[k] != null && env[k] !== "") childEnv[k] = env[k]!;
  return new Promise((res) => {
    const ch = spawn(process.execPath, ["--experimental-strip-types", "--no-warnings", join(HERE, "run.ts")], { env: childEnv, stdio: ["ignore", "pipe", "pipe"] });
    let last = "", buf = "";
    const onData = (d: Buffer) => {
      buf += d.toString();
      let i;
      while ((i = buf.indexOf("\n")) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); if (l.trim()) { last = l; say(`  run ${l.slice(0, 600)}`); } }
    };
    ch.stdout.on("data", onData); ch.stderr.on("data", onData);
    const kill = setTimeout(() => { say(`match timeout after ${MATCH_TIMEOUT_MS / 1000} s: stopping the runner`); ch.kill("SIGTERM"); setTimeout(() => ch.kill("SIGKILL"), 5000); }, MATCH_TIMEOUT_MS);
    ch.on("close", (code) => { clearTimeout(kill); res({ ok: code === 0 && /: 1\/1 complete/.test(last), line: last }); });
  });
}

function prune() {
  try {
    const runs = readdirSync(join(OUT, "runs")).filter((n) => n.startsWith("host-"));
    for (const n of H.pruneList(runs, KEEP_RUNS)) rmSync(join(OUT, "runs", n), { recursive: true, force: true });
    const logs = readdirSync(OUT).filter((n) => /^keeper-host-.*\.jsonl$/.test(n));
    for (const n of H.pruneList(logs, KEEP_RUNS)) rmSync(join(OUT, n), { force: true });
  } catch {}
}

say(`lobby host: ${L.NET} arena ${ARENA} (${arenaPk.toBase58()}), authority ${authority.toBase58()}, relay ${RELAY}, cap ${C.dailyCap}/day, floor ${H.fmtSol(C.minLamports)} SOL, poll ${POLL_MS} ms`);
await recover("start");
let st = readState();
let backoffUntil = 0, polls = 0, attempts = 0, lastReason = "", idleSince = Date.now();
const stop = () => { say("stopping"); process.exit(0); };
process.on("SIGTERM", stop); process.on("SIGINT", stop);

for (;;) {
  const now = Date.now();
  st = H.today(st, now); // a new UTC day resets the count
  const waiting = await demand();
  polls = waiting && waiting > 0 ? polls + 1 : 0;
  // chain reads only when there is demand (idle costs nothing but the relay poll)
  const pre = H.decide({ busy: !!running, waiting, demandPolls: polls, arenaStatus: H.STATUS.done, gateMode: 0, balanceLamports: C.minLamports, state: st, backoffUntil, now }, C);
  let d = pre;
  let bal: number | null = null;
  if (pre.open) {
    const a = await arenaNow();
    bal = await balance();
    d = H.decide({ busy: !!running, waiting, demandPolls: polls, arenaStatus: a.status, gateMode: a.gate, balanceLamports: bal, state: st, backoffUntil, now }, C);
  }
  view = { state: running ? "match" : d.open ? "opening" : "idle", arena: ARENA, net: L.NET, waiting, reason: d.reason, day: st.day, opened: st.opened, cap: C.dailyCap,
    failStreak: st.failStreak, minSol: Number(H.fmtSol(C.minLamports)), balanceSol: bal == null ? undefined : Number(H.fmtSol(bal)), lastSpentSol: st.lastSpentLamports == null ? null : Number(H.fmtSol(st.lastSpentLamports)), last: st.last ?? null };
  if (d.reason !== lastReason && !(d.open === false && d.quiet && /idle|demand/.test(d.reason) && /idle|demand/.test(lastReason))) say(d.reason);
  lastReason = d.reason;
  if (d.open) {
    const run = `host-${new Date().toISOString().replace(/[:.]/g, "-")}`;
    st = { ...st, opened: st.opened + 1, last: "running" };
    writeState(st); // the attempt counts before any SOL is spent
    attempts++;
    running = { run, humans: d.humans, startedAt: Date.now() };
    view = { ...view, state: "match", run, opened: st.opened };
    say(`OPEN ${run}: ${waiting} phone(s) waiting → lobby on arena ${ARENA} for ${d.humans} human(s) (≤ ${WAIT_HUMANS_S} s), bots fill the rest; ${st.opened}/${C.dailyCap} today, balance ${H.fmtSol(bal!)} SOL`);
    const r = await runMatch(d.humans, run);
    await recover("after match");
    const after = await balance();
    const spent = bal != null && after != null ? bal - after : null;
    const a = await arenaNow();
    const o = H.afterMatch(st, r.ok, spent, Date.now(), C);
    st = o.state; backoffUntil = o.backoffUntil;
    writeState(st);
    const tookS = Math.round((Date.now() - running.startedAt) / 1000);
    running = null; polls = 0; lastReason = "";
    say(`DONE ${run}: ${r.ok ? "complete" : "FAILED"} in ${tookS} s, spent ${spent == null ? "?" : H.fmtSol(spent)} SOL (${spent ?? "?"} lamports), balance ${after == null ? "?" : H.fmtSol(after)} SOL, arena status ${a.status} gate ${a.gate}`);
    prune();
    idleSince = Date.now();
    if (EXIT_AFTER && attempts >= EXIT_AFTER) { say(`exit after ${attempts} match(es) (HOST_EXIT_AFTER)`); process.exit(r.ok ? 0 : 1); }
  }
  if (IDLE_EXIT_MS && !running && Date.now() - idleSince > IDLE_EXIT_MS) { say(`exit after ${Math.round(IDLE_EXIT_MS / 1000)} s with no match (HOST_IDLE_EXIT_S), attempts ${attempts}`); process.exit(0); }
  await L.sleep(POLL_MS);
}
