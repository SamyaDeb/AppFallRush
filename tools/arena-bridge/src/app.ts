// Wiring: config from env (secrets only from files outside the repo), the lanes, the job log, the bridge, the HTTP
// server. `startEmulated` builds the same stack over the in-process chain emulator (tests, the contract suite).
import { Keypair, PublicKey } from "@solana/web3.js";
import { randomBytes } from "node:crypto";
import { existsSync, readFileSync, realpathSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { Bridge, CONFIG_DEFAULTS, type BridgeConfig } from "./bridge.ts";
import { Emulator, type EmuOpts } from "./emulator/chain.ts";
import { Pusher } from "./events.ts";
import { ARENA_PROGRAM_ID, type ProgramVersion } from "./ix.ts";
import { Rpc, httpTransport } from "./rpc.ts";
import { SeatKeys } from "./seats.ts";
import { Lane, Lanes, SlotClock, type LaneOpts } from "./sender.ts";
import { JobServer } from "./server.ts";
import { NONCES } from "./ladder.ts";
import { b58, makeLogger, unb58, type Logger } from "./util.ts";
import { Wal } from "./wal.ts";

export const CONFIG_DIR = join(homedir(), ".config/fall-rush/arena-bridge");

/** Reads KEY=VALUE lines from an env file into process.env (values already set win). Refuses group/world-readable files. */
export function loadEnvFile(path: string, required = false): Record<string, string> {
  if (!existsSync(path)) { if (required) throw new Error(`missing ${path}`); return {}; }
  const mode = statSync(path).mode & 0o777;
  if (mode & 0o077) throw new Error(`${path} must be mode 0600 (is ${mode.toString(8)})`);
  const out: Record<string, string> = {};
  for (const line of readFileSync(path, "utf8").split("\n")) {
    const m = /^\s*([A-Z0-9_]+)\s*=\s*(.*?)\s*$/.exec(line);
    if (m && !line.trimStart().startsWith("#")) out[m[1]] = m[2].replace(/^"(.*)"$/, "$1");
  }
  return out;
}

/** The seat master: 32 CSPRNG bytes (64 hex) in its own 0600 file (CP-03), never derived from another key. */
export function loadSeatMaster(path: string): Buffer {
  const v = loadEnvFile(path, true).ARENA_SEAT_MASTER;
  if (!v || !/^[0-9a-f]{64}$/i.test(v)) throw new Error(`${path}: ARENA_SEAT_MASTER must be 64 hex chars (32 random bytes)`);
  return Buffer.from(v, "hex");
}

export function loadKeypair(path: string): Keypair {
  const mode = statSync(path).mode & 0o777;
  if (mode & 0o077) throw new Error(`${path} must be mode 0600`);
  return Keypair.fromSecretKey(Uint8Array.from(JSON.parse(readFileSync(path, "utf8"))));
}

export interface Stack { bridge: Bridge; server: JobServer; wal: Wal; pusher: Pusher; port: number; url: string; emu?: Emulator; stop: () => Promise<void>;
  /** tests: a process kill — nothing in flight is awaited, the job log is closed under the background steps */
  crash: () => Promise<void> }

async function assemble(o: {
  cfg: BridgeConfig; base: Rpc; er: Rpc; erCrank: Rpc; authority: Keypair; crankPayer: Keypair; decidePayer: Keypair; master: Buffer;
  dataDir: string; token: string; gateway: string | null; port: number; log: Logger; laneOpts?: Partial<LaneOpts>; walSync?: boolean; emu?: Emulator;
  /** allow one key for authority, crank payer and decision payer (local dev only) */
  devKeys?: boolean;
}): Promise<Stack> {
  const same = (x: Keypair, y: Keypair) => x.publicKey.equals(y.publicKey);
  if (!o.devKeys && same(o.authority, o.crankPayer) && same(o.authority, o.decidePayer)) throw new Error("one key for authority, crank payer and decision payer: refused (set ARENA_BRIDGE_DEV=1 for a local dev stack)");
  const genesis = unb58(await o.er.getGenesisHash());
  const seats = new SeatKeys(o.master, genesis, o.cfg.program.toBytes());
  for (const k of [o.authority, o.crankPayer, o.decidePayer]) if (!seats.differsFrom(k.secretKey.subarray(0, 32))) throw new Error("the seat master equals a signing key's seed: refused");
  const clock = new SlotClock();
  const lanes = new Lanes(new Lane("crank", o.erCrank, o.crankPayer, clock, { ...o.laneOpts, maxUses: NONCES }), new Lane("decide", o.er, o.decidePayer, clock, { ...o.laneOpts, maxUses: NONCES }),
    // R5 B1: the authority-paid lanes (decision RPC, and the crank RPC as its failover)
    new Lane("authority", o.er, o.authority, clock, { ...o.laneOpts, maxUses: NONCES }), new Lane("authority-crank", o.erCrank, o.authority, clock, { ...o.laneOpts, maxUses: NONCES }));
  const baseLane = new Lane("base", o.base, o.decidePayer, new SlotClock(), { ...o.laneOpts, maxAgeSlots: 60 });
  const wal = new Wal(o.dataDir, { sync: o.walSync ?? true });
  const pusher = new Pusher(wal, o.gateway, o.token, o.log);
  const bridge = new Bridge(o.cfg, { genesis: b58(genesis), base: o.base, er: o.er, lanes, baseLane, authority: o.authority, seats, wal, events: pusher, log: o.log });
  // keys of finished matches outlived their match: compact them away at start (review: compaction in production)
  // a finished match whose econ commits are not done yet stays (resume runs them; review M6)
  const finished = new Set([...wal.matches.values()].filter((m) => (m.state === "settled" || m.state === "aborted") && !(m.econPending && !m.econDone)).map((m) => m.m));
  const createOf = new Set([...wal.matches.values()].filter((m) => finished.has(m.m)).map((m) => String(m.key)));
  for (const j of wal.jobs.values()) if (!j.m && createOf.has(j.k)) j.m = [...wal.matches.values()].find((m) => m.key === j.k)?.m;
  if (finished.size) { wal.compact(finished); o.log("wal_compacted", { matches: finished.size }); }
  const resumed = await bridge.resume();
  if (Object.keys(resumed).length) o.log("resume", resumed);
  const server = new JobServer(bridge, { token: o.token, log: o.log, createHoldMs: o.cfg.createHoldMs });
  const port = await server.listen(o.port);
  o.log("listening", { port, version: o.cfg.version, arenas: o.cfg.arenaIds, emulator: !!o.emu });
  return {
    bridge, server, wal, pusher, port, url: `http://127.0.0.1:${port}`, emu: o.emu,
    stop: async () => { await server.close(); await bridge.stop(); await pusher.stop(); wal.close(); },
    crash: async () => {
      bridge.stopped = true;
      wal.close();
      for (const c of bridge.matches.values()) void c.poller.stop(true);
      void pusher.stop();
      await server.close();
    },
  };
}

/** The bridge over the in-process chain emulator. */
export async function startEmulated(o: {
  dataDir: string; token: string; port?: number; gateway?: string | null; arenaIds?: number[]; version?: ProgramVersion; emu?: Partial<EmuOpts>;
  cfg?: Partial<BridgeConfig>; master?: Buffer; quiet?: boolean; laneOpts?: Partial<LaneOpts>; walSync?: boolean; emulator?: Emulator; authority?: Keypair;
  crankPayer?: Keypair; decidePayer?: Keypair; devKeys?: boolean;
}): Promise<Stack> {
  const authority = o.authority ?? Keypair.generate();
  const version = o.version ?? "1.2";
  const w3c = o.cfg?.w3c ?? true;
  const emu = o.emulator ?? new Emulator({ authority: authority.publicKey, version, w3c, ...o.emu });
  const arenaIds = o.arenaIds ?? [5, 6];
  if (!o.emulator) for (const id of arenaIds) emu.setupArena(id);
  const rpc = new Rpc(emu.transport(), "emu");
  const cfg: BridgeConfig = { ...CONFIG_DEFAULTS, program: ARENA_PROGRAM_ID, validator: new PublicKey("mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev"), vrfQueue: new PublicKey("Sc9MJUngNbQXSXGP3F67KvKwVnhaYn6kcioxXNVowYT"), version, arenaIds, allowSeed: true, onSeed: (s) => { emu.forcedSeed = s; }, ...o.cfg };
  return assemble({
    cfg, base: rpc, er: rpc, erCrank: rpc, authority, crankPayer: o.crankPayer ?? Keypair.generate(), decidePayer: o.decidePayer ?? Keypair.generate(), master: o.master ?? randomBytes(32), devKeys: o.devKeys,
    dataDir: o.dataDir, token: o.token, gateway: o.gateway ?? null, port: o.port ?? 0, log: makeLogger(o.quiet ?? true), laneOpts: o.laneOpts, walSync: o.walSync, emu,
  });
}

/** R5 B2: the W3c build (cp/e-settle f746af6: join_agent(slot, wallet, callsign) + the Match, econ accounts on the gated
 * starts). `ARENA_W3C=1` / `0` decides; without it the W3c build is the default and `ARENA_JOIN_LEGACY=1` selects the
 * v1.2-P shape. */
export function w3cFromEnv(e: Record<string, string | undefined>): boolean {
  if (e.ARENA_W3C !== undefined && e.ARENA_W3C !== "") {
    if (e.ARENA_W3C !== "1" && e.ARENA_W3C !== "0") throw new Error("ARENA_W3C must be 1 or 0");
    return e.ARENA_W3C === "1";
  }
  return e.ARENA_JOIN_LEGACY !== "1";
}

/** The bridge configuration from the environment (startFromEnv; tests). */
export function bridgeConfigFromEnv(e: Record<string, string | undefined>): BridgeConfig {
  return {
    ...CONFIG_DEFAULTS,
    program: new PublicKey(e.ARENA_PROGRAM_ID ?? ARENA_PROGRAM_ID.toBase58()),
    version: (e.ARENA_PROGRAM_VERSION as ProgramVersion) ?? "1.2",
    w3c: w3cFromEnv(e),
    arenaIds: (e.ARENA_IDS ?? "5").split(",").map(Number),
    validator: new PublicKey(e.ER_VALIDATOR ?? "mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev"),
    vrfQueue: new PublicKey(e.VRF_QUEUE ?? "Sc9MJUngNbQXSXGP3F67KvKwVnhaYn6kcioxXNVowYT"),
    allowSeed: false,
  };
}

/** Solana devnet's genesis hash (`getGenesisHash`): the devnet switch checks the base RPC against it at start. */
export const DEVNET_GENESIS = "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG";
/** the live Fall Rush program: never the bridge's program */
export const LIVE_PROGRAM_ID = "4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4";
const LOCAL_VALIDATOR = "mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev", LOCAL_VRF_QUEUE = "Sc9MJUngNbQXSXGP3F67KvKwVnhaYn6kcioxXNVowYT";

/** ARENA_NET=devnet (A6, Phase F step 3): the static checks, as r5/setup.ts's devnet mode. Every setting is explicit
 * (no localhost / ~/.config/solana/id.json fallbacks), RPCs are remote and not mainnet, the program is not the live one,
 * the validator / VRF queue are not the local stack's, no dev keys; key files do not resolve under ~/Downloads/FallRush.
 * The bridge itself never airdrops. Returns the problems (empty = OK). */
export function devnetProblems(e: Record<string, string | undefined>): string[] {
  const p: string[] = [];
  const need = ["BASE_RPC_URL", "ER_RPC_URL", "ARENA_PROGRAM_ID", "ARENA_IDS", "ER_VALIDATOR", "VRF_QUEUE", "ARENA_AUTHORITY_KEYPAIR", "BRIDGE_DECIDE_PAYER_KEYPAIR", "BRIDGE_CRANK_PAYER_KEYPAIR", "ARENA_SEAT_MASTER_FILE", "ARENA_BRIDGE_DATA"];
  for (const k of need) if (!e[k]) p.push(`${k} must be set`);
  for (const k of ["BASE_RPC_URL", "ER_RPC_URL", "CRANK_ER_RPC_URL"]) {
    const u = e[k];
    if (!u) continue;
    let host = "";
    try { host = new URL(u).hostname; } catch { p.push(`${k} is not a URL`); continue; }
    if (/^(localhost|127\.|0\.0\.0\.0|\[::1\]|::1)/.test(host)) p.push(`${k} points at a local stack`);
    // FIN-07: app.fallrush.fun is our gateway / spectator / relay host, never a Solana or rollup RPC, so the RPCs keep
    // refusing every fallrush.fun host (the gateway's check_hosts refuses it as ARENA_ER_RPC_URL too)
    if (/mainnet|fallrush\.fun/i.test(u)) p.push(`${k} must not be mainnet / fallrush.fun`);
  }
  if (e.ARENA_PROGRAM_ID === LIVE_PROGRAM_ID) p.push("ARENA_PROGRAM_ID is the live program");
  if (e.ER_VALIDATOR === LOCAL_VALIDATOR) p.push("ER_VALIDATOR is the local stack's validator");
  if (e.VRF_QUEUE === LOCAL_VRF_QUEUE) p.push("VRF_QUEUE is the local test queue");
  if (e.ARENA_BRIDGE_DEV === "1") p.push("ARENA_BRIDGE_DEV=1 (dev keys) is local only");
  for (const k of ["ARENA_AUTHORITY_KEYPAIR", "BRIDGE_DECIDE_PAYER_KEYPAIR", "BRIDGE_CRANK_PAYER_KEYPAIR", "ARENA_SEAT_MASTER_FILE"]) {
    const f = e[k];
    if (!f) continue;
    let real = f;
    try { real = realpathSync(f); } catch { /* a missing file fails at load */ }
    if (real.startsWith(join(homedir(), "Downloads/FallRush"))) p.push(`${k} resolves under ~/Downloads/FallRush`);
  }
  return p;
}
/** The base RPC must be Solana devnet (genesis hash, not the URL text). */
export async function checkDevnetGenesis(base: Rpc): Promise<void> {
  const g = await base.getGenesisHash();
  if (g !== DEVNET_GENESIS) throw new Error(`ARENA_NET=devnet: the base RPC's genesis hash is ${g}, not devnet's`);
}

/** The bridge against real RPC endpoints: the local MagicBlock stack (default) or, with ARENA_NET=devnet, Solana devnet
 * + devnet-as under devnetProblems / checkDevnetGenesis. */
export async function startFromEnv(env = process.env): Promise<Stack> {
  const fileEnv = loadEnvFile(env.ARENA_BRIDGE_ENV_FILE ?? join(CONFIG_DIR, ".env"));
  const e = { ...fileEnv, ...env } as Record<string, string | undefined>;
  const net = e.ARENA_NET ?? "local";
  if (net !== "local" && net !== "devnet") throw new Error("ARENA_NET: local | devnet");
  if (net === "devnet") { const p = devnetProblems(e); if (p.length) throw new Error(`ARENA_NET=devnet refused: ${p.join("; ")}`); }
  const token = e.ARENA_BRIDGE_TOKEN;
  if (!token || token.length < 16) throw new Error("ARENA_BRIDGE_TOKEN (≥ 16 chars) is required");
  const master = loadSeatMaster(e.ARENA_SEAT_MASTER_FILE ?? join(CONFIG_DIR, "seat-master.env"));
  const authority = loadKeypair(e.ARENA_AUTHORITY_KEYPAIR ?? join(homedir(), ".config/solana/id.json"));
  const decidePayer = e.BRIDGE_DECIDE_PAYER_KEYPAIR ? loadKeypair(e.BRIDGE_DECIDE_PAYER_KEYPAIR) : authority;
  const crankPayer = e.BRIDGE_CRANK_PAYER_KEYPAIR ? loadKeypair(e.BRIDGE_CRANK_PAYER_KEYPAIR) : decidePayer;
  const t = Number(e.RPC_TIMEOUT_MS ?? 15_000);
  const base = new Rpc(httpTransport(e.BASE_RPC_URL ?? "http://localhost:8899", t), "base");
  const er = new Rpc(httpTransport(e.ER_RPC_URL ?? "http://localhost:7799", t), "er");
  const erCrank = new Rpc(httpTransport(e.CRANK_ER_RPC_URL ?? e.ER_RPC_URL ?? "http://localhost:7799", t), "er-crank");
  const cfg = bridgeConfigFromEnv(e);
  if (net === "devnet") await checkDevnetGenesis(base);
  return assemble({ cfg, base, er, erCrank, authority, crankPayer, decidePayer, master, devKeys: e.ARENA_BRIDGE_DEV === "1", dataDir: e.ARENA_BRIDGE_DATA ?? join(homedir(), ".local/state/fall-rush/arena-bridge"), token, gateway: e.ARENA_GATEWAY_URL ?? null, port: Number(e.ARENA_BRIDGE_PORT ?? 8791), log: makeLogger() });
}
