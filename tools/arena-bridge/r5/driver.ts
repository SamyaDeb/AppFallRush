// R5 driver (critical path item 6): the gateway (ARENA_CHAIN=bridge) + the W4 bridge + the Arena program on the local
// MagicBlock stack, N full 12-agent matches with scripted house seats, every gate's chain World against the gateway's
// preview, kills of the bridge, parallel matches on the pool's arenas. Run by scripts/a4-r5.sh (stack + set-up first).
//
// Evidence per match (docs/proof/a4/r5/<run>/m<i>.json + gates dump): the chain World at every gate read by this
// driver from the rollup itself (getMultipleAccounts, processed, 25 ms) hashed with World::hash (FNV-1a 64), compared
// with (a) the gateway's replay record of the beat (its preview hash, `verified`) and (b) the `verify` frame the
// gateway published to spectators; P0 = any difference, a `reload` frame, a gateway P0 alert or `arena_p0_total` > 0.
//
// House seats: every seat is a house seat (ARENA_SEAT_FILL=house); at each `beat_open` the driver reads each live
// seat's StateView and acts: ~20 % AUTO, else a legal non-AUTO intent of the round's mode with a legal argument
// (rival id / region / route / side / shelf / star), deterministic per (seed, match, beat, seat). A refused intent is
// replaced by `auto` (counted). Econ (R5_ECON=harness): open_markets for the match (the bridge does not), a Champion bet,
// one Chaos Drop bought in the Final's RUSH; at `markets_pending` (the bridge's Track F stub) the driver settles the 5
// markets, writes the receipt and finalizes, then restarts the bridge when no other match runs so it releases the arena
// (labelled in the results; not the bridge's own settle).
// Kills: R5_KILL=mid-beat (the gateway reaches the bridge through proxy.ts, which parks one group of seats' commit
// jobs of the kill beat; once the chain shows the other group's partial commit mask of that beat (kill.ts) the bridge is
// SIGKILLed, restarted, and the parked commits are forwarded to it; no partial mask within R5_KILL_WAIT_MS → the next
// decision beat, up to R5_KILL_TRIES; never a kill on mask 0) | advance-gate (SIGKILL as soon as an advance is seen
// on chain and its gate is not reached); the bridge restarts R5_RESTART_MS later; one kill per match at a seeded
// decision beat in kill.ts killWindow (by --rounds; R5_KILL_FROM / R5_KILL_TO override).
// Crown (FIN-01): the house seats carry the run's throwaway claim key (scripts/a4-r5.sh, R5_HOUSE_CLAIM_PUBKEY); a house
// champion's receipt must have VAULT and its Crown asset must be owned by the ArenaVault PDA (`settle.crownGate`);
// R5_CLAIM=1 then claims it with that key (claim.ts) and records the result.
// A6 devnet (R5_REMOTE=1, scripts/a6-devnet-matches.sh): the gateway + bridge are the VPS containers (A12), reached
// through an SSH tunnel on R5_GATEWAY_PORT / R5_BRIDGE_PORT; nothing is spawned except `ssh … docker logs -f` per
// container (R5_SSH_KEY, R5_SSH_HOST; never logged) for the bridge's lifecycle lines and the gateway's alerts. No kill,
// no harness stand-in, no restart in this mode. Every log line is written with `api-key=` values redacted.
import { spawn, type ChildProcess } from "node:child_process";
import { createWriteStream, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { homedir } from "node:os";
import { join } from "node:path";
import { PublicKey } from "@solana/web3.js";
import { ARENA_STATUS, decodeArena, decodeMatch, decodeWorldAcc } from "../src/layout.ts";
import { loadEnvFile } from "../src/app.ts";
import { b58, sleep } from "../src/util.ts";
import { claimCrownOnChain } from "./claim.ts";
import { crownGate, runVerdict } from "./gates.ts";
import { runStateDirs } from "./statedir.ts";
import { CommitHoldProxy } from "./proxy.ts";
import { killBeat, killWindow, splitForKill, waitPartial } from "./kill.ts";
import { Rpc, httpTransport } from "../src/rpc.ts";
import { BASE_URL, ER_URL, E, P, ROOT, X, base, decodeDrops, decodeMarket, decodeReceipt, er, fnv64, info, loadKp, send, waitFor, ONE_RUSH, MARKETS } from "./lib.ts";

// ------------------------------------------------------------------ config
const env = process.env;
const RUN_DIR = env.R5_RUN_DIR!;
const STATE = env.R5_STATE ?? join(homedir(), ".local/state/fall-rush/arena-r5");
// this run's own bridge / gateway state (statedir.ts): fresh per run, kept across the harness's kills and restarts
const RUN_STATE = runStateDirs(STATE, env.R5_RUN_DIR ?? "", env.R5_RUN_STATE);
const MATCHES = Number(env.R5_MATCHES ?? 1);
const PARALLEL = Number(env.R5_PARALLEL ?? 1);
const KILL = (env.R5_KILL ?? "none") as "none" | "mid-beat" | "advance-gate";
const ROUNDS = (env.R5_ROUNDS ?? "full") as "full" | "final_only";
const SEED = Number(env.R5_SEED ?? 1);
const ECON = (env.R5_ECON ?? "bridge") as "none" | "bridge";
// the pre-Track-F stand-in (harness settles the markets when the bridge stops in markets_pending): off unless asked
const STANDIN = env.R5_TRACKF_STANDIN === "1";
// FIN-01: the run's throwaway house claim key (public key file for the gateway; the keypair only for R5_CLAIM=1)
const CLAIM_PUB_FILE = env.R5_HOUSE_CLAIM_PUBKEY_FILE ?? "", CLAIM_PUB = env.R5_HOUSE_CLAIM_PUBKEY ?? "", CLAIM_KP = env.R5_HOUSE_CLAIM_KEYPAIR ?? "";
const CLAIM = env.R5_CLAIM === "1";
const PACE = env.R5_PACE ?? "1";
// mid-beat: how long to wait for a partial commit mask in one beat, and how many decision beats to try (kill.ts)
const KILL_WAIT_MS = Number(env.R5_KILL_WAIT_MS ?? 15_000), KILL_MAX_TRIES = Number(env.R5_KILL_TRIES ?? 8);
const RESTART_MS = Number(env.R5_RESTART_MS ?? 1500);
const MATCH_TIMEOUT_MS = Number(env.R5_MATCH_TIMEOUT_MS ?? 90 * 60_000);
const ARENAS = (env.R5_ARENAS ?? "5,6").split(",").map(Number);
const REMOTE = env.R5_REMOTE === "1";
if (REMOTE && (KILL !== "none" || STANDIN)) throw new Error("R5_REMOTE=1: no kills and no Track F stand-in on the VPS stack");
const GW_BIN = env.R5_GATEWAY_BIN ?? "";
const GW_PORT = Number(env.R5_GATEWAY_PORT ?? 8790), BR_PORT = Number(env.R5_BRIDGE_PORT ?? 8791);
const GW = `http://127.0.0.1:${GW_PORT}`, BR = `http://127.0.0.1:${BR_PORT}`;
// --kill mid-beat: the gateway talks to the bridge through the commit-hold proxy (proxy.ts)
const PROXY_PORT = Number(env.R5_BRIDGE_PROXY_PORT ?? 8792);
const proxy = KILL === "mid-beat" ? new CommitHoldProxy({ host: "127.0.0.1", port: BR_PORT }) : null;
if (proxy) await proxy.listen(PROXY_PORT);
const ENV_DIR = env.R5_ENV_DIR ?? join(homedir(), ".config/fall-rush/arena-r5");
if (!RUN_DIR || (!GW_BIN && !REMOTE)) throw new Error("R5_RUN_DIR and R5_GATEWAY_BIN are required (run through scripts/a4-r5.sh)");
mkdirSync(RUN_DIR, { recursive: true });
const gwSecrets = loadEnvFile(join(ENV_DIR, "gateway.env"), true); // 0600, never printed
const SERVICE = gwSecrets.ARENA_SERVICE_TOKEN;
const wallet = loadKp(env.R5_AUTHORITY ?? join(homedir(), ".config/solana/id.json"));
const buyer = loadKp(join(STATE, "keys/buyer.json"));
const maps: PublicKey[] = JSON.parse(readFileSync(join(STATE, "setup.json"), "utf8")).maps.map((k: string) => new PublicKey(k));
const T0 = Date.now();
/** an RPC URL's key never reaches a log or a result file */
export const redact = (s: string) => s.replace(/api-key=[^&\s"']+/gi, "api-key=<redacted>");
const note = (s: string) => { const l = redact(`[${((Date.now() - T0) / 1000).toFixed(1)}s] ${s}`); console.log(l); events.write(l + "\n"); };
const events = createWriteStream(join(RUN_DIR, "driver.log"), { flags: "a" });

function rng(seed: number) { let s = seed >>> 0; return () => { s = (s + 0x6d2b79f5) >>> 0; let t = s; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
const hseed = (...xs: number[]) => xs.reduce((h, x) => Math.imul(h ^ (x >>> 0), 0x9e3779b1) >>> 0, 0x811c9dc5);
const pct = (xs: number[], p: number) => { if (!xs.length) return null; const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor((s.length - 1) * p))]; };

// ------------------------------------------------------------------ processes
class Proc {
  name: string; cmd: string; args: string[]; envx: Record<string, string>; log: ReturnType<typeof createWriteStream>;
  child: ChildProcess | null = null; starts = 0; kills: { at: number; signal: string; why: string }[] = [];
  onLine: ((l: string) => void) | null = null;
  /** R5_REMOTE: the `docker logs -f` tail is re-opened (from a few seconds back) if ssh drops, until stop() */
  respawn: (() => string[]) | null = null; stopping = false;
  constructor(name: string, cmd: string, args: string[], envx: Record<string, string>) {
    this.name = name; this.cmd = cmd; this.args = args; this.envx = envx;
    this.log = createWriteStream(join(RUN_DIR, `${name}.log`), { flags: "a" });
  }
  start() {
    this.starts++;
    this.log.write(`\n=== ${this.name} start #${this.starts} ${new Date().toISOString()}\n`);
    const c = spawn(this.cmd, this.args, { env: { ...process.env, ...this.envx }, stdio: ["ignore", "pipe", "pipe"], cwd: ROOT });
    let buf = "";
    const take = (d: Buffer) => { const t = redact(d.toString()); this.log.write(t); buf += t; let i; while ((i = buf.indexOf("\n")) >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); this.onLine?.(l); } };
    c.stdout!.on("data", take); c.stderr!.on("data", take);
    c.on("exit", (code, sig) => {
      this.log.write(`=== ${this.name} exit code ${code} signal ${sig}\n`);
      if (this.child === c) this.child = null;
      if (this.respawn && !this.stopping) setTimeout(() => { if (!this.stopping && !this.child) { this.args = this.respawn!(); this.start(); } }, 2000);
    });
    this.child = c;
  }
  async stop(signal: NodeJS.Signals, why: string) {
    const c = this.child;
    this.stopping = true;
    if (!c) return;
    this.kills.push({ at: Date.now() - T0, signal, why });
    const done = new Promise<void>((r) => c.once("exit", () => r()));
    c.kill(signal);
    await Promise.race([done, sleep(15_000)]);
    if (this.child === c) { c.kill("SIGKILL"); await done; }
  }
}
async function healthy(url: string, ms = 60_000) { return !!(await waitFor(async () => (await fetch(`${url}/healthz`, { signal: AbortSignal.timeout(2000) })).ok, ms, 200)); }

const sshArgs = () => ["-o", "BatchMode=yes", "-o", "ConnectTimeout=30", "-o", "ServerAliveInterval=15", ...(env.R5_SSH_CONTROL ? ["-o", "ControlMaster=no", "-o", `ControlPath=${env.R5_SSH_CONTROL}`] : []), "-i", env.R5_SSH_KEY!, env.R5_SSH_HOST!];
const SINCE = new Date().toISOString();
const bridge = REMOTE ? new Proc("bridge", "ssh", [...sshArgs(), `docker logs -f --since ${SINCE} arena-bridge`], {}) : new Proc("bridge", process.execPath, ["--no-warnings", join(ROOT, "tools/arena-bridge/src/main.ts")], {
  ARENA_W3C: "1", ARENA_BRIDGE_ENV_FILE: join(ENV_DIR, "bridge.env"), ARENA_IDS: ARENAS.join(","), ARENA_PROGRAM_VERSION: env.R5_PROGRAM_VERSION ?? "1.2",
  ARENA_BRIDGE_DATA: RUN_STATE.bridgeData, ARENA_BRIDGE_PORT: String(BR_PORT), ARENA_GATEWAY_URL: GW, ARENA_NET: "local",
});
const gateway = REMOTE ? new Proc("gateway", "ssh", [...sshArgs(), `docker logs -f --since ${SINCE} arena-gateway`], {}) : new Proc("gateway", GW_BIN, [], {
  ...gwSecrets, ARENA_CHAIN: "bridge", ARENA_LOCAL_STACK: "1", ARENA_BRIDGE_URL: proxy ? `http://127.0.0.1:${PROXY_PORT}` : BR, ARENA_ER_RPC_URL: "http://127.0.0.1:7799", ARENA_MAPS_DIR: join(ROOT, "maps"),
  ARENA_STATE_DIR: RUN_STATE.gatewayState, ARENA_BIND: `127.0.0.1:${GW_PORT}`, ARENA_PUBLIC_URL: GW, ARENA_PACE: PACE, ARENA_SEAT_FILL: "house",
  ...(CLAIM_PUB_FILE ? { ARENA_HOUSE_CLAIM_PUBKEY_FILE: CLAIM_PUB_FILE, ARENA_HOUSE_CLAIM_PIN: CLAIM_PUB } : {}),
});
// bridge log lines (JSON on stderr): per match lifecycle and stats
const bridgeEv: { ev: string; m?: string; [k: string]: any }[] = [];
bridge.onLine = (l) => { if (!l.startsWith("{")) return; try { const o = JSON.parse(l); if (o.ev !== "tx" || o.what) bridgeEv.push(o); } catch {} };
if (REMOTE) for (const p of [bridge, gateway]) p.respawn = () => [...p.args.slice(0, -1), p.args[p.args.length - 1].replace(/--since \S+/, `--since ${new Date(Date.now() - 5000).toISOString()}`)];
const gwAlerts: any[] = [];
gateway.onLine = (l) => { if (!l.includes('"level":"alert"')) return; try { gwAlerts.push({ t: Date.now() - T0, ...JSON.parse(l) }); } catch {} };

async function restartBridge(signal: NodeJS.Signals, why: string) {
  if (REMOTE) throw new Error(`restartBridge (${why}): never on the VPS stack`);
  await bridge.stop(signal, why);
  await sleep(signal === "SIGKILL" ? RESTART_MS : 200);
  bridge.start();
  const ok = await healthy(BR, 60_000);
  note(`bridge restarted (${why}, ${signal}): ${ok ? "healthy" : "NOT healthy"}`);
  return ok;
}

// ------------------------------------------------------------------ gateway API
const auth = { authorization: `Bearer ${SERVICE}`, "content-type": "application/json" };
async function gw(method: string, path: string, body?: unknown, timeoutMs = 15_000): Promise<any> {
  const r = await fetch(`${GW}${path}`, { method, headers: auth, body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(timeoutMs) });
  const t = await r.text();
  try { return JSON.parse(t); } catch { return { error: `HTTP ${r.status}: ${t.slice(0, 200)}` }; }
}
async function metricsP0(): Promise<number> {
  const t = await (await fetch(`${GW}/metrics`)).text();
  return Number(/arena_p0_total (\d+)/.exec(t)?.[1] ?? NaN);
}

// the gate watcher's own client: a short timeout, so one dropped request (devnet-as) cannot hide a run of short beats
// (devnet m3: 3 poll errors at the 15 s default hid beats 38-45 of 5-71 ticks each)
// (devnet m5: 7 poll errors hid the gates of two 60-tick Final beats): R5_WATCHERS independent pollers (default 1 on the
// local stack, 3 with R5_REMOTE), each with its own client, started staggered; the first to see a gate records it
const WATCHERS = Number(env.R5_WATCHERS ?? (REMOTE ? 3 : 1));
const erWatch = Array.from({ length: WATCHERS }, (_, k) => new Rpc(httpTransport(ER_URL, Number(env.R5_WATCH_TIMEOUT_MS ?? 2500)), `er-watch-${k}`));
// ------------------------------------------------------------------ one match
interface Gate { beat: number; arenaBeat: number; gateTick: number; tick: number; hash: string; t: number; round: number; phase: number; bytes: Buffer }
let running = 0;
let pendingRestart: string[] = [];
let killPlan: { match: number; beat: number } | null = null;

async function playMatch(i: number): Promise<any> {
  const r = rng(hseed(SEED, i));
  const t0 = Date.now();
  const res: any = { match: i, seed: SEED, rounds: ROUNDS, econ: ECON, kill: KILL, pace: PACE, houseClaim: CLAIM_PUB || null };
  // create (Busy = no free arena: wait, restart the bridge first if a Track F stand-in left an arena leased)
  let created: any = null;
  // A6 devnet: R5_ATTACH_WORLD=<id> drives an already running world (its house seats act from now on; gates before the
  // attach are missing, so such a run is never a gated proof); R5_CREATE_TRIES (default 40 × 10 s) waits for a free arena
  if (env.R5_ATTACH_WORLD) {
    const w = env.R5_ATTACH_WORLD;
    created = { id: w, seats: (await (await fetch(`${GW}/replay/${w}`)).json()).seats, attached: true };
    res.attached = true;
  }
  for (let a = 0; a < Number(env.R5_CREATE_TRIES ?? 40) && !created; a++) {
    if (pendingRestart.length && running === 0) { const why = pendingRestart.join(","); pendingRestart = []; await restartBridge("SIGTERM", `release arenas after the harness settle (${why})`); }
    const c = await gw("POST", "/internal/v1/worlds", { rounds: ROUNDS }, 400_000).catch((e) => ({ error: String(e) }));
    if (c.id) { created = c; break; }
    note(`m${i}: create refused (${String(c.error).slice(0, 160)}); retry in 10 s`);
    await sleep(10_000);
  }
  if (!created) return { ...res, outcome: "create_failed" };
  running++;
  const world = created.id as string;
  const seats: { slot: number; id: string; kind: string }[] = created.seats;
  res.world = world; res.createS = (Date.now() - t0) / 1000;
  const house = seats.filter((s) => s.kind === "HOUSE");
  const st0 = await gw("GET", `/internal/v1/worlds/${world}/seats/${house[0].id}/state`);
  const m = new PublicKey(st0.onchain.match);
  let arenaId = -1;
  for (const id of ARENAS) { const a = await info(er, P.arena(id)); if (a && b58(decodeArena(a.data).matchAccount) === m.toBase58()) arenaId = id; }
  const arena = P.arena(arenaId), worldAcc = P.world(arena), drops = P.drops(arena);
  res.matchPda = m.toBase58(); res.arenaId = arenaId; res.houseSeats = house.length;
  note(`m${i}: world ${world} match ${m.toBase58()} arena ${arenaId} (${house.length} house seats, create ${res.createS}s)`);

  // ---- chain watcher: every gate's World from the rollup
  const gates = new Map<number, Gate>();
  const advances = new Map<number, number>();
  let stop = false, lastA: any = null, lastW: any = null, dropCount = 0;
  const onGate: ((g: Gate) => void)[] = [], onAdvance: ((beat: number) => void)[] = [];
  let pollErr = 0;
  const watcher = Promise.all(erWatch.map(async (cli, k) => {
    await sleep(k * 30);
    while (!stop) {
      try {
        const v = (await cli.getMultipleAccounts([arena.toBase58(), worldAcc.toBase58(), drops.toBase58()])).value;
        if (v[0] && v[1]) {
          const a = decodeArena(v[0].data), w = decodeWorldAcc(v[1].data);
          lastA = a; lastW = w;
          if (v[2]) dropCount = decodeDrops(v[2].data).count;
          if (b58(a.matchAccount) === m.toBase58()) {
            const beat = a.beat - 1;
            if (a.gateReached && w.partPending === 0) {
              if (!gates.has(beat)) {
                const g: Gate = { beat, arenaBeat: a.beat, gateTick: a.gateTick, tick: w.tick, hash: fnv64(w.bytes), t: Date.now() - t0, round: w.round, phase: w.roundPhase, bytes: Buffer.from(w.bytes) };
                gates.set(beat, g);
                for (const f of onGate) f(g);
              }
            } else if (!a.gateReached && !advances.has(beat)) { advances.set(beat, Date.now() - t0); for (const f of onAdvance) f(beat); }
          }
        }
      } catch { pollErr++; }
      await sleep(25);
    }
  }));

  // ---- spectator frames (what the gateway displays)
  const verify: any[] = [], reloads: any[] = [], chainEv: Record<string, Set<string>> = { commit: new Set(), reveal: new Set(), advance: new Set(), settle: new Set(), abort: new Set() };
  const chainEvN: Record<string, number> = { commit: 0, reveal: 0, advance: 0, settle: 0, abort: 0 };
  let wsFrames = 0, wsReconnects = 0, lastBeatSeen = 0;
  const wsLoop = (async () => {
    while (!stop) {
      await new Promise<void>((done) => {
        const ws = new WebSocket(`ws://127.0.0.1:${GW_PORT}/v1/watch/${world}?from_beat=${lastBeatSeen}`);
        ws.onmessage = (e) => {
          wsFrames++;
          let o: any; try { o = JSON.parse(String(e.data)); } catch { return; }
          if (typeof o.beat === "number") lastBeatSeen = Math.max(lastBeatSeen, o.beat);
          if (o.t === "verify" && !verify.some((x) => x.beat === o.beat)) verify.push({ beat: o.beat, tick: o.tick, hash: o.hash, ok: o.ok, unverified: !!o.unverified, t: Date.now() - t0 });
          else if (o.t === "reload") reloads.push({ beat: o.beat, tick: o.tick, hash: o.hash, resync: !!o.resync });
          else if (o.t === "chain" && chainEv[o.kind]) { chainEvN[o.kind]++; if (o.tx) chainEv[o.kind].add(o.tx); }
        };
        ws.onclose = () => done(); ws.onerror = () => done();
        const iv = setInterval(() => { if (stop) { clearInterval(iv); ws.close(); } }, 500);
      });
      if (!stop) { wsReconnects++; await sleep(500); }
    }
  })();

  // ---- house seats
  const intents = { submitted: 0, nonAuto: 0, auto: 0, refused: 0, byMode: {} as Record<string, number>, decisionBeats: 0, late: 0 };
  const acted = new Set<number>();
  const WORDS: Record<string, string[]> = { region: ["N", "NE", "E", "SE", "S", "SW", "W", "NW", "CENTER"], route: ["fast", "safe", "left", "right"], side: ["left", "right"], shelf: ["upper", "lower"], star: ["golden", "nearest", "far_side"] };
  async function actSeat(beat: number, seat: string) {
    const rs = rng(hseed(SEED, i, beat, Number(seat.length) * 131 + seats.findIndex((s) => s.id === seat)));
    const st = await gw("GET", `/internal/v1/worlds/${world}/seats/${seat}/state`).catch(() => null);
    if (!st || !st.you?.alive || st.phase !== "decide" || st.beat !== beat) return;
    const legal = (st.legal_intents ?? []).filter((x: any) => x.name !== "auto");
    let body: any = { intent: "auto", beat };
    if (legal.length && rs() >= 0.2) {
      const l = legal[Math.floor(rs() * legal.length)];
      let arg: string | undefined;
      if (l.arg_kind === "rival") { const rv = (st.rivals ?? []).filter((x: any) => x.alive && !x.is_you); arg = rv.length ? rv[Math.floor(rs() * rv.length)].id : undefined; }
      else if (WORDS[l.arg_kind]) arg = WORDS[l.arg_kind][Math.floor(rs() * WORDS[l.arg_kind].length)];
      body = { intent: l.name, arg, beat, say: `r5 ${l.name}` };
      intents.byMode[st.mode] = (intents.byMode[st.mode] ?? 0) + 1;
    }
    intents.submitted++;
    if (body.intent === "auto") intents.auto++; else intents.nonAuto++;
    const out = await gw("POST", `/internal/v1/worlds/${world}/seats/${seat}/act`, body, 20_000).catch((e) => ({ error: String(e) }));
    if (out?.error && body.intent !== "auto") {
      // the gateway refused it (not possible now, beat closed): AUTO for this seat, so the beat does not wait for the deadline
      if (/already closed/.test(String(out.error))) { intents.late++; return; }
      intents.refused++;
      await gw("POST", `/internal/v1/worlds/${world}/seats/${seat}/act`, { intent: "auto", beat }, 20_000).catch(() => null);
    }
  }
  let killDone = false;
  // the kill beat fits the match length (kill.ts killWindow: final_only vs a full League)
  let killBeatIdx = KILL === "none" ? -1 : killBeat(ROUNDS, r, env);
  const kill: any = KILL === "none" ? null : { mode: KILL, atDecisionBeat: killBeatIdx, window: killWindow(ROUNDS, env), tries: [] as any[] };
  const slotOf = new Map(seats.map((s) => [s.id, s.slot]));
  async function onBeatOpen(beat: number, live: string[]) {
    if (acted.has(beat)) return;
    acted.add(beat);
    intents.decisionBeats++;
    if (KILL === "mid-beat" && !killDone && intents.decisionBeats >= killBeatIdx && (!killPlan || killPlan.match === i)) {
      // A4 §9.6 (3): act one group, wait for a partial commit mask of this beat on chain, SIGKILL, act the rest
      const split = splitForKill(live.map((s) => slotOf.get(s)!).filter((x) => x !== undefined), r);
      if (!split) { kill.tries.push({ beat, skipped: "fewer than 2 live seats" }); killBeatIdx = intents.decisionBeats + 1; return void (await Promise.all(live.map((s) => actSeat(beat, s)))); }
      killPlan = { match: i, beat };
      // the gateway commits a beat's seats all at once (beat.rs decide): the proxy parks the held slots' commit jobs
      // of this beat so only the first group lands (proxy.ts); every seat acts as usual
      proxy!.arm(beat, split.held);
      const acts = Promise.all(live.map((s) => actSeat(beat, s)));
      const seen = await waitPartial(() => (lastA && b58(lastA.matchAccount) === m.toBase58() ? { commitMask: lastA.commitMask, beat: lastA.beat, advanced: advances.has(beat) } : null), beat, split.first, split.held, KILL_WAIT_MS);
      const a = lastA;
      if (!seen) {
        proxy!.release();
        kill.tries.push({ beat, first: split.first, held: split.held, commitMask: a?.commitMask, chainBeat: a?.beat, parked: proxy!.heldCount, partialSeen: false });
        note(`m${i}: no partial commit mask at beat ${beat} within ${KILL_WAIT_MS} ms (mask ${a?.commitMask?.toString(16)}, chain beat ${a?.beat}, parked ${proxy!.heldCount}); the kill moves to the next decision beat`);
        killPlan = null;
        if (kill.tries.length < KILL_MAX_TRIES) killBeatIdx = intents.decisionBeats + 1; else { killDone = true; kill.gaveUp = true; }
        await acts;
        return;
      }
      killDone = true;
      kill.beat = beat; kill.first = split.first; kill.held = split.held; kill.partialSeen = true; kill.parked = proxy!.heldCount;
      kill.chainAtKill = a ? { beat: a.beat, gateReached: a.gateReached, commitMask: a.commitMask, revealMask: a.revealMask } : null;
      kill.tKill = Date.now() - t0;
      note(`m${i}: KILL mid-beat at beat ${beat} (partial commit mask ${a?.commitMask?.toString(16)}: first ${split.first} landed, held ${split.held} parked ${proxy!.heldCount})`);
      // the parked commits go to the restarted bridge: commit jobs in flight across the kill
      try { kill.restartOk = await restartBridge("SIGKILL", `mid-beat m${i} beat ${beat}`); } finally { proxy!.release(); }
      killPlan = null;
      await acts;
      return;
    }
    await Promise.all(live.map((s) => actSeat(beat, s)));
  }
  if (KILL === "advance-gate") onAdvance.push((beat) => {
    if (killDone || (killPlan && killPlan.match !== i) || intents.decisionBeats < killBeatIdx) return;
    killDone = true; killPlan = { match: i, beat };
    const a = lastA;
    kill.beat = beat; kill.tKill = Date.now() - t0; kill.chainAtKill = a ? { beat: a.beat, gateReached: a.gateReached, tick: lastW?.tick } : null;
    note(`m${i}: KILL between advance and gate: advance of beat ${beat} seen on chain, gate not reached (tick ${lastW?.tick})`);
    void restartBridge("SIGKILL", `advance-gate m${i} beat ${beat}`).then((ok) => { kill.restartOk = ok; kill.gateAfterKill = gates.has(beat); killPlan = null; });
  });
  // SSE: beat_open → act for the live seats
  const sse = (async () => {
    while (!stop) {
      try {
        const rq = await fetch(`${GW}/internal/v1/worlds/${world}/events`, { headers: auth });
        const rd = rq.body!.getReader();
        let buf = "";
        // catch up: a beat that opened before the subscription
        const st = await gw("GET", `/internal/v1/worlds/${world}/seats/${house[0].id}/state`).catch(() => null);
        if (st?.phase === "decide") void onBeatOpen(st.beat, house.map((s) => s.id));
        while (!stop) {
          const { value, done } = await rd.read();
          if (done) break;
          buf += Buffer.from(value).toString();
          let k;
          while ((k = buf.indexOf("\n\n")) >= 0) {
            const blk = buf.slice(0, k); buf = buf.slice(k + 2);
            const data = blk.split("\n").filter((x) => x.startsWith("data:")).map((x) => x.slice(5).trim()).join("");
            let o: any; try { o = JSON.parse(data); } catch { continue; }
            if (o.event === "beat_open") void onBeatOpen(o.beat, o.seats);
          }
        }
      } catch {}
      if (!stop) await sleep(300);
    }
  })();

  // ---- econ: markets, a bet, a Chaos Drop
  // econ: the bridge opens the 5 markets at create (Track F) and binds the DropQueue; the driver bets and buys a drop
  const econ: any = ECON === "none" ? { mode: "none" } : { mode: "bridge", bet: null, drop: null, attempts: { bet: 0, drop: 0 } };
  if (ECON === "bridge") {
    const dq = await info(er, drops);
    econ.dropQueueBound = !!dq && decodeDrops(dq.data).match.equals(m);
    const mk0 = await info(er, X.market(arenaId, 0));
    econ.marketsOpenedByBridge = !!mk0 && decodeMarket(mk0.data).match.equals(m);
    note(`m${i}: bridge opened markets ${econ.marketsOpenedByBridge}, DropQueue bound ${econ.dropQueueBound}`);
    let busy = false;
    onGate.push((g) => {
      if (busy) return;
      busy = true;
      void (async () => {
        if (!econ.bet && econ.attempts.bet < 30) {
          econ.attempts.bet++;
          const slot = Math.floor(r() * 12);
          const b = await send(er, [E.placeBet(buyer.publicKey, arenaId, 0, m, slot, 10n * ONE_RUSH)], [buyer], { tries: 2 });
          if (!b.err) econ.bet = { market: 0, outcome: slot, amount: "10 RUSH", tx: b.sig, beat: g.beat }; else econ.lastBetErr = b.err;
        }
        if (!econ.drop && econ.attempts.drop < 40 && g.round === 4 && g.phase === 3) {
          econ.attempts.drop++;
          const d = await send(er, [E.buyDrop(buyer.publicKey, arenaId, 3)], [buyer], { tries: 2 });
          if (!d.err) { econ.drop = { kind: 3, tx: d.sig, beat: g.beat, tick: g.tick }; note(`m${i}: Chaos Drop bought (wind gust) at beat ${g.beat}`); } else econ.lastDropErr = d.err;
        }
        busy = false;
      })();
    });
  }

  // ---- wait for the end (the gateway run finished: settled, aborted or overdue), standing in for Track F
  let outcome = "timeout";
  let harnessSettle: any = null;
  const deadline = Date.now() + MATCH_TIMEOUT_MS;
  while (Date.now() < deadline) {
    await sleep(1000);
    const st = await gw("GET", `/internal/v1/worlds/${world}/seats/${house[0].id}/state`).catch(() => null);
    if (st?.status === "finished") { outcome = "finished"; break; }
    if (ECON === "bridge" && STANDIN && !harnessSettle && bridgeEv.some((e) => e.ev === "markets_pending" && e.m === m.toBase58())) {
      harnessSettle = await trackFStandIn(i, arenaId, m);
      pendingRestart.push(`m${i}`);
      if (running === 1) { pendingRestart = []; await restartBridge("SIGTERM", `release arena ${arenaId} after the harness settle of m${i}`); harnessSettle.bridgeRestarted = true; }
    }
  }
  const tEnd = Date.now();
  await sleep(1500); // last frames
  stop = true;
  await Promise.race([Promise.all([watcher, wsLoop]), sleep(3000)]);
  void sse;
  running--;

  // ---- collect
  const replay = await (await fetch(`${GW}/replay/${world}`)).json().catch(() => null) as any;
  writeFileSync(join(RUN_DIR, `m${i}-replay.json`), redact(JSON.stringify(replay)));
  const recs: any[] = replay?.beats ?? [];
  const cmp = { replayBeats: recs.length, chainGates: gates.size, compared: 0, equal: 0, mismatch: [] as any[], missingChain: [] as number[], notVerified: [] as number[], tickDiff: [] as any[], verifyFrames: verify.length, verifyOk: 0, verifyBad: [] as any[], verifyMissingChain: 0, reloads: reloads.length };
  for (const rec of recs) {
    const g = gates.get(rec.beat);
    if (!rec.verified) cmp.notVerified.push(rec.beat);
    if (!g) { cmp.missingChain.push(rec.beat); continue; }
    cmp.compared++;
    if (g.hash === rec.hash) cmp.equal++;
    else cmp.mismatch.push({ beat: rec.beat, chain: g.hash, chainTick: g.gateTick, preview: rec.hash, previewTick: rec.start_tick + rec.ticks });
    if (g.gateTick !== rec.start_tick + rec.ticks) cmp.tickDiff.push({ beat: rec.beat, chainGateTick: g.gateTick, worldTick: g.tick, startTick: rec.start_tick, ticks: rec.ticks });
  }
  for (const v of verify) {
    const g = gates.get(v.beat);
    if (!g) { cmp.verifyMissingChain++; continue; }
    if (v.ok && v.hash === g.hash) cmp.verifyOk++; else cmp.verifyBad.push({ beat: v.beat, frame: v.hash, ok: v.ok, chain: g.hash });
  }
  const myAlerts = gwAlerts.filter((a) => a.world === world);
  const p0Alerts = myAlerts.filter((a) => /P0|p0_suspect/.test(a.what));
  // gates dump (R5GV1): magic, then per gate: beat i32, gate tick u32, len u32, World bytes
  const parts: Buffer[] = [Buffer.from("R5GV1\0\0\0")];
  for (const g of [...gates.values()].sort((a, b) => a.beat - b.beat)) { const h = Buffer.alloc(12); h.writeInt32LE(g.beat); h.writeUInt32LE(g.gateTick, 4); h.writeUInt32LE(g.bytes.length, 8); parts.push(h, g.bytes); }
  writeFileSync(join(RUN_DIR, `m${i}-gates.bin.gz`), gzipSync(Buffer.concat(parts)));
  // per-beat wall time: gate to gate (chain), and the decision beats only
  const gs = [...gates.values()].sort((a, b) => a.beat - b.beat);
  const beatMs = gs.slice(1).map((g, k) => g.t - gs[k].t);
  // the end on Solana
  const mb = await info(base, m);
  const settle: any = mb ? { owner: mb.owner === P.program.toBase58() ? "program (back on Solana)" : mb.owner, ...decodeMatch(mb.data), vrfSeed: undefined } : null;
  if (mb && settle) {
    settle.receipt = decodeReceipt(mb.data);
    // B4: the bridge mints the vault Crown (finalize_match_action, else its mint_rewards(13) retry): wait for it, the
    // harness never mints it any more
    const owed = !!settle.receipt.vault && settle.owner.startsWith("program");
    const crown = owed ? await waitFor(() => info(base, X.crown(m)), 120_000, 1_000) : await info(base, X.crown(m));
    const vaultPda = arenaId >= 0 ? X.vault(P.arena(arenaId)).toBase58() : null;
    const crownOwner = crown ? new PublicKey(crown.data.subarray(1, 33)).toBase58() : null;
    settle.crown = crown ? { exists: true, owner: crownOwner, vault: settle.receipt.vault, ownerIsVault: crownOwner === vaultPda } : { exists: false, note: owed ? "owed to the vault, not minted by the bridge" : "no Crown owed (no VAULT in the receipt)" };
    // FIN-01 gate: with a house claim key every house champion owes a Crown: VAULT, not NO_CROWN, the Crown asset owned
    // by the ArenaVault PDA ["vault", arena]
    const champ = seats.find((s) => s.slot === settle.champion);
    settle.crownGate = {
      houseClaimKey: CLAIM_PUB || null, champion: settle.champion, championKind: champ?.kind ?? null,
      vault: !!(settle.receipt.xflags & 1), noCrown: !!(settle.receipt.flags & 16), vaultPda, crownOwner, receiptVault: settle.receipt.vault ?? null,
      ...crownGate({ claimPub: CLAIM_PUB || null, championKind: champ?.kind ?? null, receipt: settle.receipt, vaultPda, crownOwner }),
    };
    if (settle.crownGate.ok === false) note(`m${i}: CROWN GATE FAILED: ${JSON.stringify(settle.crownGate)}`);
    // optional: claim it with the run's claim key (after the gate is recorded; the Crown then leaves the vault)
    if (CLAIM && settle.crownGate.ok && champ && CLAIM_KP) {
      settle.claim = await claimCrownOnChain({ base, baseUrl: BASE_URL, match: m, callsign: champ.id, claimKey: loadKp(CLAIM_KP) }).catch((e) => ({ error: String((e as Error)?.message ?? e).slice(0, 300) }));
      note(`m${i}: claim_crown ${JSON.stringify(settle.claim)}`);
    }
  }
  // markets after the match
  const mk: any[] = [];
  for (let k = 0; k < MARKETS; k++) { const a = await info(er, X.market(arenaId, k)); if (a) { const v = decodeMarket(a.data); mk.push({ k, match: v.match.toBase58() === m.toBase58(), status: v.status, pool: v.pool.toString(), bets: v.nBets, paid: v.nPaid }); } }
  econ.markets = mk; econ.dropQueueCount = dropCount;
  econ.dropsInReplay = recs.filter((x) => x.drops || x.drop_cut).map((x) => ({ beat: x.beat, drop_cut: x.drop_cut, drops: x.drops }));
  // crank CU: a sample of the rollup's latest transactions on the WorldAcc
  const crankCu = await sampleCrankCu(worldAcc);
  const bstats = bridgeEv.filter((e) => e.m === m.toBase58());
  const fin = bstats.find((e) => e.ev === "match_final");
  const result = {
    ...res, outcome, champion: settle?.champion, chainStatus: settle?.status, wallS: (tEnd - t0) / 1000,
    beats: recs.length, decisionBeats: intents.decisionBeats, beatMs: { n: beatMs.length, p50: pct(beatMs, 0.5), p95: pct(beatMs, 0.95), max: pct(beatMs, 1), perBeat: gs.slice(1).map((g, k) => [g.beat, g.t - gs[k].t, g.gateTick - gs[k].gateTick]) },
    preview: cmp, p0: { total: cmp.mismatch.length + cmp.verifyBad.length + cmp.reloads + p0Alerts.length, alerts: p0Alerts, gatewayCounterGlobal: await metricsP0().catch(() => null) },
    intents, tx: { commitEvents: chainEvN.commit, commitTxs: chainEv.commit.size, revealEvents: chainEvN.reveal, revealTxs: chainEv.reveal.size, advanceEvents: chainEvN.advance, advanceTxs: chainEv.advance.size, settleTx: [...chainEv.settle], abortTx: [...chainEv.abort], sample: { commit: [...chainEv.commit].slice(0, 3), reveal: [...chainEv.reveal].slice(0, 3), advance: [...chainEv.advance].slice(0, 3) } },
    bridge: fin ? fin.stats : null, bridgeAlerts: bstats.filter((e) => /ALERT|error|retry/.test(e.ev)).map((e) => ({ ev: e.ev, err: e.err ?? e.reason })), bridgeResume: bridgeEv.filter((e) => e.ev === "resume" || (e.ev === "resumed" && e.m === m.toBase58())),
    crankCu, kill, econ, harnessSettle, settle, gatewayAlerts: myAlerts.filter((a) => !/P0/.test(a.what)).slice(0, 50),
    ws: { frames: wsFrames, reconnects: wsReconnects }, pollErrors: pollErr,
  };
  writeFileSync(join(RUN_DIR, `m${i}.json`), redact(JSON.stringify(result, (_k, v) => (typeof v === "bigint" ? v.toString() : v instanceof Uint8Array ? Buffer.from(v).toString("hex") : v), 1)));
  note(`m${i}: ${outcome} champion ${settle?.champion} chain ${settle?.status} beats ${recs.length} gates ${gates.size} equal ${cmp.equal}/${cmp.compared} P0 ${result.p0.total} wall ${result.wallS}s`);
  return result;
}

/** Track F stand-in (the bridge's settleMarkets is a stub): settle + pay the 5 markets, write the receipt, finalize. */
async function trackFStandIn(i: number, id: number, m: PublicKey) {
  const out: any = { by: "r5 harness (bridge Track F stub)", settle: [], t: Date.now() - T0 };
  note(`m${i}: bridge reports markets_pending: harness settles the markets, writes the receipt, finalizes`);
  for (let k = 0; k < MARKETS; k++) {
    for (let round = 0; round < 8; round++) {
      const a = await info(er, X.market(id, k));
      if (!a) break;
      const v = decodeMarket(a.data);
      if (!v.match.equals(m) || v.status === 3) break;
      const unpaid = [...new Set(v.bets.filter((b) => !b.paid).map((b) => b.wallet.toBase58()))].slice(0, 12).map((s) => new PublicKey(s));
      const s = await send(er, [E.settle(wallet.publicKey, id, k, m, unpaid)], [wallet], { cu: 400_000 });
      out.settle.push({ k, tx: s.sig, err: s.err });
      if (s.err || unpaid.length === 0) break;
    }
  }
  const w = await send(er, [E.writeReceipt(wallet.publicKey, id, m, maps, false)], [wallet], { cu: 400_000 });
  out.writeReceipt = { tx: w.sig, err: w.err };
  const f = await send(er, [E.finalizeMatch(wallet.publicKey, m)], [wallet]);
  out.finalize = { tx: f.sig, err: f.err };
  out.backOnSolana = !!(await waitFor(async () => (await info(base, m))?.owner === P.program.toBase58(), 90_000, 500));
  note(`m${i}: harness settle: receipt ${w.err ? JSON.stringify(w.err) : "ok"}, finalize ${f.err ? JSON.stringify(f.err) : "ok"}, back on Solana ${out.backOnSolana}`);
  return out;
}

async function sampleCrankCu(acc: PublicKey) {
  try {
    const sigs: any[] = await er.t("getSignaturesForAddress", [acc.toBase58(), { limit: 400, commitment: "confirmed" }]);
    const cus: number[] = [];
    let seen = 0;
    for (const s of sigs.filter((x) => !x.err).slice(0, 400)) {
      if (cus.length >= 60) break;
      const t = await er.getTransaction(s.signature).catch(() => null);
      seen++;
      if (t && !t.err && t.cu != null && t.logs.some((l) => /Instruction: Crank/i.test(l))) cus.push(t.cu);
    }
    return cus.length ? { n: cus.length, inspected: seen, max: Math.max(...cus), p50: pct(cus, 0.5), avg: Math.round(cus.reduce((a, b) => a + b, 0) / cus.length), of: "latest landed cranks on the WorldAcc" } : { n: 0, inspected: seen, sigs: sigs.length };
  } catch (e) { return { error: String((e as Error).message).slice(0, 200) }; }
}

// ------------------------------------------------------------------ main
note(`R5 driver: matches ${MATCHES} parallel ${PARALLEL} rounds ${ROUNDS} kill ${KILL} econ ${ECON} pace ${PACE} seed ${SEED} arenas ${ARENAS.join(",")}`);
gateway.start();
bridge.start();
if (!(await healthy(BR)) || !(await healthy(GW)) || !bridge.child || !gateway.child) { /* alive: a port held by another service must not pass */ note("bridge or gateway not healthy: abort run"); await bridge.stop("SIGTERM", "end"); await gateway.stop("SIGTERM", "end"); process.exit(1); }
const results: any[] = [];
let next = 1;
await Promise.all(Array.from({ length: Math.min(PARALLEL, MATCHES) }, async () => {
  while (next <= MATCHES) {
    const i = next++;
    try { results.push(await playMatch(i)); } catch (e) { note(`m${i}: driver error ${(e as Error).stack}`); results.push({ match: i, outcome: "driver_error", error: String((e as Error).message) }); }
  }
}));
await bridge.stop("SIGTERM", "end of run");
await gateway.stop("SIGTERM", "end of run");
results.sort((a, b) => a.match - b.match);
const summary = {
  matches: results.length, finished: results.filter((x) => x.outcome === "finished" && x.chainStatus === "completed").length,
  p0Total: results.reduce((s, x) => s + (x.p0?.total ?? 0), 0), wallS: (Date.now() - T0) / 1000,
  bridgeStarts: bridge.starts, bridgeKills: bridge.kills, gatewayStarts: gateway.starts,
  perMatch: results.map((x) => ({ match: x.match, arena: x.arenaId, outcome: x.outcome, chain: x.chainStatus, champion: x.champion, beats: x.beats, decisionBeats: x.decisionBeats, equal: x.preview ? `${x.preview.equal}/${x.preview.compared}` : null, missingChain: x.preview?.missingChain?.length, notVerified: x.preview?.notVerified?.length, p0: x.p0?.total, wallS: x.wallS, beatMsP50: x.beatMs?.p50, beatMsP95: x.beatMs?.p95, nonAuto: x.intents?.nonAuto, refused: x.intents?.refused, drop: !!x.econ?.drop, bet: !!x.econ?.bet, kill: x.kill ? `${x.kill.mode}@${x.kill.beat}${x.kill.partialSeen === false || x.kill.gaveUp ? "(no partial mask)" : ""}` : null, crownGate: x.settle ? x.settle.crownGate?.ok ?? null : "no settle", crankCuMax: x.crankCu?.max })),
};
// one overall verdict (gates.ts): every gate check of every match; the exit code follows it
const verdict = runVerdict(results, { econ: ECON, kill: KILL, claimPub: CLAIM_PUB || null });
const out = { ...summary, pass: verdict.pass, failed: verdict.failed, crownGate: verdict.crownGate, gates: { run: verdict.run, perMatch: verdict.perMatch } };
writeFileSync(join(RUN_DIR, "summary.json"), redact(JSON.stringify(out, null, 1)));
note(`summary: ${JSON.stringify(summary.perMatch)}`);
note(`R5 run: ${summary.finished}/${summary.matches} completed on chain, P0 ${summary.p0Total}; gate ${verdict.pass ? "PASS" : `FAIL (${verdict.failed.join(", ")})`}`);
process.exit(verdict.pass ? 0 : 1);
