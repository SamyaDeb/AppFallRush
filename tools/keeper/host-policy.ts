// A12 lobby host: the pure decisions of tools/keeper/host.ts (no RPC, no keys, no clock of its own).
// Tests: node --experimental-strip-types --no-warnings --test tools/keeper/host-policy.test.ts
//
// The host opens a realtime lobby on ONE arena only when a phone is waiting for one (the relay's /status
// waitingLobby), at most one match at a time, at most `dailyCap` per UTC day, and never below `minLamports` of game
// authority balance. Every refusal has a reason the host logs once per change.

export const ARENA_PROGRAM = "7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4";
export const N = 12;
/** Arena status bytes (programs/fall_rush/src/sim.rs arena_status). */
export const STATUS = { idle: 0, lobby: 1, running: 2, done: 3, aborted: 4 } as const;
/** Raw Arena account offsets (infra/arena/vps/relay-chain.json arenaLayout; gate_mode as relay.mjs GATE_MODE_OFFSET). */
export const ARENA_STATUS_OFFSET = 1409;
export const GATE_MODE_OFFSET = 1432;
export const LAMPORTS = 1_000_000_000;

export interface HostCfg {
  dailyCap: number;
  minLamports: number;
  demandPolls: number; // consecutive polls with a waiting phone before opening (a phone that cancels at once is no demand)
  maxFailStreak: number; // consecutive failed matches → stop opening until the next UTC day (or a restart)
  failBackoffMs: number;
}
export const DEFAULTS: HostCfg = { dailyCap: 6, minLamports: Math.round(0.03 * LAMPORTS), demandPolls: 2, maxFailStreak: 3, failBackoffMs: 120_000 };

/** Env → config; refuses nonsense instead of guessing (a cap of 0 is allowed: the host then never opens). */
export function cfgFromEnv(env: Record<string, string | undefined>): HostCfg | string {
  const num = (k: string, d: number) => (env[k] == null || env[k] === "" ? d : Number(env[k]));
  const c: HostCfg = {
    dailyCap: num("HOST_DAILY_CAP", DEFAULTS.dailyCap),
    minLamports: Math.round(num("HOST_MIN_BALANCE_SOL", DEFAULTS.minLamports / LAMPORTS) * LAMPORTS),
    demandPolls: num("HOST_DEMAND_POLLS", DEFAULTS.demandPolls),
    maxFailStreak: num("HOST_MAX_FAILS", DEFAULTS.maxFailStreak),
    failBackoffMs: num("HOST_FAIL_BACKOFF_S", DEFAULTS.failBackoffMs / 1000) * 1000,
  };
  if (!Number.isInteger(c.dailyCap) || c.dailyCap < 0 || c.dailyCap > 100) return "HOST_DAILY_CAP must be an integer 0..100";
  if (!(c.minLamports >= 0.01 * LAMPORTS)) return "HOST_MIN_BALANCE_SOL must be >= 0.01";
  if (!Number.isInteger(c.demandPolls) || c.demandPolls < 1) return "HOST_DEMAND_POLLS must be an integer >= 1";
  if (!Number.isInteger(c.maxFailStreak) || c.maxFailStreak < 1) return "HOST_MAX_FAILS must be an integer >= 1";
  if (!(c.failBackoffMs >= 0)) return "HOST_FAIL_BACKOFF_S must be >= 0";
  return c;
}

/** Where the host may run at all. Devnet: only arena 1 (arena 2 is the AI-agent bridge's, 3 is not ours), only the
 * Arena program, never a mainnet RPC. Local stack: any arena. */
export function guardTarget(o: { net: string; arena: number; programId: string; rpcUrl?: string }): string | null {
  if (o.programId !== ARENA_PROGRAM) return `program ${o.programId} is not the Arena program (set FR_PROGRAM=arena)`;
  if (o.net !== "local" && o.net !== "devnet") return `P2_NET must be local or devnet, not ${o.net}`;
  if (!Number.isInteger(o.arena) || o.arena < 0 || o.arena > 255) return "ARENA must be 0..255";
  if (o.net === "devnet" && o.arena !== 1) return `devnet: the lobby host runs on arena 1 only, not ${o.arena}`;
  if (o.rpcUrl && /mainnet/i.test(o.rpcUrl)) return "SOLANA_RPC_URL names mainnet";
  return null;
}

/** The relay's /status body → waiting players (distinct wallets), or null when unreadable (= no demand). */
export function demandOf(body: unknown): number | null {
  const w = (body as any)?.waitingLobby;
  return Number.isInteger(w) && w >= 0 ? w : null;
}

export const dayKey = (nowMs: number) => new Date(nowMs).toISOString().slice(0, 10);

export interface HostState { day: string; opened: number; failStreak: number; lastSpentLamports?: number | null; last?: string }
/** The persisted counters for today: a new UTC day resets the count and the failure streak. */
export function today(s: Partial<HostState> | null, nowMs: number): HostState {
  const day = dayKey(nowMs);
  if (!s || s.day !== day) return { day, opened: 0, failStreak: 0, lastSpentLamports: s?.lastSpentLamports ?? null, last: s?.last };
  return { day, opened: Number(s.opened) || 0, failStreak: Number(s.failStreak) || 0, lastSpentLamports: s.lastSpentLamports ?? null, last: s.last };
}

export interface Snapshot {
  busy: boolean; // a match of ours is running
  waiting: number | null; // relay demand (null = relay unreadable)
  demandPolls: number; // consecutive polls so far with waiting > 0 (this one included)
  arenaStatus: number | null; // null = arena unreadable
  gateMode: number | null;
  balanceLamports: number | null; // null = unknown
  state: HostState;
  backoffUntil: number;
  now: number;
}
export type Decision = { open: true; humans: number; reason: "open" } | { open: false; reason: string; quiet?: boolean };

/** One poll: open a lobby now? The order matters: idle (no demand) is decided before any chain read is needed, so an
 * idle host costs nothing but the relay poll. */
export function decide(s: Snapshot, c: HostCfg): Decision {
  if (s.busy) return { open: false, reason: "busy: a match is running", quiet: true };
  if (s.waiting == null) return { open: false, reason: "relay status unreadable (no demand)" };
  if (s.waiting <= 0) return { open: false, reason: "idle: no phone waiting", quiet: true };
  if (s.demandPolls < c.demandPolls) return { open: false, reason: `demand ${s.demandPolls}/${c.demandPolls} polls`, quiet: true };
  if (s.state.opened >= c.dailyCap) return { open: false, reason: `daily cap reached (${s.state.opened}/${c.dailyCap} on ${s.state.day} UTC)` };
  if (s.state.failStreak >= c.maxFailStreak) return { open: false, reason: `stopped: ${s.state.failStreak} failed matches in a row today` };
  if (s.now < s.backoffUntil) return { open: false, reason: `backoff after a failed match (${Math.ceil((s.backoffUntil - s.now) / 1000)} s)`, quiet: true };
  if (s.arenaStatus == null || s.gateMode == null) return { open: false, reason: "arena unreadable" };
  if (s.gateMode !== 0) return { open: false, reason: `arena is gated (gate_mode ${s.gateMode}): never hosted` };
  if (s.arenaStatus === STATUS.lobby || s.arenaStatus === STATUS.running) return { open: false, reason: `arena busy (status ${s.arenaStatus})` };
  if (s.balanceLamports == null) return { open: false, reason: "game authority balance unknown" };
  if (s.balanceLamports < c.minLamports) return { open: false, reason: `low balance: ${fmtSol(s.balanceLamports)} SOL < ${fmtSol(c.minLamports)} SOL, not opening` };
  return { open: true, humans: Math.min(N, s.waiting), reason: "open" };
}

/** After a match attempt: the counters (the attempt itself was counted when it opened). */
export function afterMatch(s: HostState, ok: boolean, spentLamports: number | null, nowMs: number, c: HostCfg): { state: HostState; backoffUntil: number } {
  const st = { ...s, failStreak: ok ? 0 : s.failStreak + 1, lastSpentLamports: spentLamports, last: ok ? "ok" : "failed" };
  return { state: st, backoffUntil: ok ? 0 : nowMs + c.failBackoffMs };
}

export const fmtSol = (l: number) => (l / LAMPORTS).toFixed(4);

/** Logs never carry an RPC key: `api-key=…` query values and the given secret URLs are replaced. */
export function redact(s: string, secrets: (string | undefined)[] = []): string {
  let out = s;
  for (const x of secrets) if (x && x.length > 8) out = out.split(x).join("<rpc>");
  return out.replace(/(api[-_]?key=)[^&\s"'\]\)}]+/gi, "$1REDACTED");
}

/** Raw Arena bytes (rollup copy) → status / gate. */
export function arenaView(d: Uint8Array | null): { status: number | null; gate: number | null } {
  if (!d || d.length <= ARENA_STATUS_OFFSET) return { status: null, gate: null };
  return { status: d[ARENA_STATUS_OFFSET], gate: d.length > GATE_MODE_OFFSET ? d[GATE_MODE_OFFSET] : 0 };
}

/** Oldest-first names to delete so that only `keep` of the newest remain (names carry a sortable timestamp). */
export function pruneList(names: string[], keep: number): string[] {
  const s = [...names].sort();
  return s.slice(0, Math.max(0, s.length - keep));
}
