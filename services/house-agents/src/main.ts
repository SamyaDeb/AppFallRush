// CLI.
//   tsx src/main.ts match [--rounds full|final_only] [--seed <hex32>] [--brain scripted|llm|auto] [--out runs/x.json]
//       create a world on the gateway (League Night route), run every house seat until the match ends, print a summary
//       (--world <id>: join an existing world instead of creating one)
//   tsx src/main.ts serve
//       attach a worker to every running world with house seats (polls /v1/worlds), expose /metrics
// Env: see .env.example. Secrets come from an env file outside git, loaded with HOUSE_ENV_FILE=<path> or --env <path>.
import { mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname } from "node:path";
import { makeBudget, pickBrain } from "./brains.js";
import { loadConfig, type Config } from "./config.js";
import { Gateway } from "./gateway.js";
import { Metrics } from "./metrics.js";
import { loadPersonas, seatProfile } from "./personas.js";
import { WorldRunner } from "./runner.js";
import { matchSummary } from "./summary.js";
import { runCaster, type CasterReport } from "./caster.js";
import { sdkMessages } from "./brain/llm.js";

function flag(args: string[], name: string): string | undefined {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : undefined;
}

export function seatIds(seats: unknown): string[] {
  if (!Array.isArray(seats)) return [];
  return seats.map((s) => (typeof s === "string" ? s : s && typeof s === "object" && typeof (s as { id?: unknown }).id === "string" ? (s as { id: string }).id : "")).filter(Boolean);
}

function logger(c: Config): (o: Record<string, unknown>) => void {
  return c.log === "quiet" ? () => {} : (o) => process.stderr.write(JSON.stringify({ t: new Date().toISOString(), ...o }) + "\n");
}

export async function runMatch(c: Config, args: string[], metrics = new Metrics()): Promise<Record<string, unknown>> {
  const personas = loadPersonas(c.personasFile);
  const gw = new Gateway(c.gatewayUrl, c.serviceToken.reveal());
  const body: { rounds?: "full" | "final_only"; seed?: string } = {};
  const rounds = flag(args, "rounds");
  if (rounds === "full" || rounds === "final_only") body.rounds = rounds;
  const seed = flag(args, "seed");
  if (seed) body.seed = seed;
  // on the real chain a create can be refused while no arena is free (the bridge's pool: 503 / Busy, e.g. an arena
  // still releasing after its match settled): retry every 10 s, up to 40 times (as R5's driver)
  let created: { id?: string; error?: string; seats?: unknown } = {};
  // --world <id>: play the house seats of an existing world (e.g. a lobby an outside agent opened with /v1/start);
  // its house seats are picked up from beat_open, the caster attaches to it as well
  const join = flag(args, "world");
  if (join) {
    created = { id: join, seats: [] };
    // a lobby is not on the internal routes until it closes (the gateway then creates the world): wait for it
    for (let i = 0; i < 600; i++) {
      const ws = (await gw.worlds().catch(() => [])) as { id: string; phase?: string }[];
      const w = ws.find((x) => x.id === join);
      if (w && w.phase !== "lobby") break;
      await new Promise((r) => setTimeout(r, 1_000));
    }
  }
  for (let attempt = 0; !join && attempt < 40; attempt++) {
    try {
      created = (await gw.createWorld(body)) as typeof created;
    } catch (e) {
      created = { error: String((e as Error).message) };
    }
    if (created.id) break;
    if (!/503|busy|unreachable|no free|unavailable/i.test(created.error ?? "")) break;
    process.stderr.write(JSON.stringify({ t: new Date().toISOString(), ev: "create_retry", attempt, err: String(created.error).slice(0, 160) }) + "\n");
    await new Promise((r) => setTimeout(r, 10_000));
  }
  if (!created.id) throw new Error(`create world failed: ${created.error ?? "no id"}`);
  let brainKind = (flag(args, "brain") ?? c.brain) as Config["brain"];
  const log = logger(c);
  const budget = makeBudget(c, metrics, log);
  if (brainKind === "llm" && !budget.startMatch()) {
    log({ ev: "matches_per_hour_cap", cap: c.maxMatchesPerHour, brain: "scripted (resting)" });
    brainKind = "scripted";
  }
  // W5-07 in-match A/B: --ab <armA>,<armB> [--swap]. Arm A = even roster slots (odd with --swap), arm B = the rest.
  const ab = flag(args, "ab")?.split(",") as Config["brain"][] | undefined;
  const swap = args.includes("--swap");
  const arms = new Map<string, string>();
  const seatsList = seatIds(created.seats);
  let brainFor = pickBrain(brainKind, c, personas, metrics, budget);
  if (ab && ab.length === 2) {
    const [A, B] = ab as [Config["brain"], Config["brain"]];
    const fa = pickBrain(A, c, personas, metrics, budget);
    const fb = pickBrain(B, c, personas, metrics, budget);
    seatsList.forEach((s, i) => arms.set(s, (i % 2 === 0) !== swap ? `A:${A}` : `B:${B}`));
    brainFor = (p) => (arms.get(p.seat)?.startsWith("A:") ? fa(p) : fb(p));
  }
  const t0 = Date.now();
  const r = new WorldRunner(gw, created.id, (s) => seatProfile(personas, s), brainFor, metrics, {
    decisionTimeoutMs: c.decisionTimeoutMs,
    deadlineMarginMs: c.deadlineMarginMs,
    staleMs: 30_000,
    log,
  });
  r.addSeats(seatIds(created.seats));
  log({ ev: "match_start", world: created.id, brain: brainKind, ...body });
  // --caster rules | llm: the house caster on the public caster role, attached to this world
  const casterMode = flag(args, "caster");
  let casterP: Promise<CasterReport | undefined> = Promise.resolve(undefined);
  if (casterMode === "rules" || casterMode === "llm") {
    const tier = personas.tiers[personas.caster.tier]!;
    const transcript = flag(args, "transcript") ?? `${c.stateDir}/caster-${created.id}.jsonl`;
    casterP = runCaster(gw, {
      world: created.id,
      transcript,
      ...(casterMode === "llm" && c.anthropicKey ? { api: sdkMessages(c.anthropicKey.reveal(), c.decisionTimeoutMs), tier, budget } : {}),
      timeoutMs: c.decisionTimeoutMs,
      maxLines: 400,
      log,
    }).catch((e: unknown) => {
      log({ ev: "caster_failed", err: String((e as Error).message).slice(0, 160) });
      return undefined;
    });
  }
  await r.run();
  const caster = await casterP;
  const summary = { world: created.id, brain: brainKind, seed: seed ?? null, rounds: body.rounds ?? "full", wall_s: (Date.now() - t0) / 1000, ...(await matchSummary(gw, created.id, r, arms)), ...(caster ? { caster } : {}) };
  const out = flag(args, "out");
  if (out) {
    mkdirSync(dirname(out), { recursive: true });
    writeFileSync(out, JSON.stringify({ summary, records: r.records }, null, 1));
  }
  return summary;
}

async function serve(c: Config): Promise<void> {
  const personas = loadPersonas(c.personasFile);
  const gw = new Gateway(c.gatewayUrl, c.serviceToken.reveal());
  const metrics = new Metrics();
  const log = logger(c);
  const budget = makeBudget(c, metrics, log);
  const brainFor = pickBrain(c.brain, c, personas, metrics, budget);
  const restingFor = pickBrain("scripted", c, personas, metrics, budget);
  const running = new Map<string, WorldRunner>();
  const [host, port] = c.metricsBind.split(":");
  createServer((req, res) => {
    if (req.url === "/metrics") {
      metrics.gauge("house_worlds_active", running.size);
      res.writeHead(200, { "content-type": "text/plain; version=0.0.4" }).end(metrics.render());
    } else if (req.url === "/healthz") res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ ok: true, worlds: [...running.keys()] }));
    else res.writeHead(404).end();
  }).listen(Number(port), host);
  log({ ev: "serve", metrics: c.metricsBind, brain: c.brain });
  for (;;) {
    try {
      const ws = (await gw.worlds()) as { id: string; phase?: string }[];
      for (const w of ws) {
        if (running.has(w.id) || w.phase === "ended" || w.phase === "aborted") continue;
        const llmOk = c.brain !== "llm" || budget.startMatch();
        if (!llmOk) log({ ev: "matches_per_hour_cap", world: w.id, brain: "scripted (resting)" });
        const r = new WorldRunner(gw, w.id, (s) => seatProfile(personas, s), llmOk ? brainFor : restingFor, metrics, { decisionTimeoutMs: c.decisionTimeoutMs, deadlineMarginMs: c.deadlineMarginMs, staleMs: 30_000, log });
        running.set(w.id, r);
        void r.run().finally(() => running.delete(w.id));
      }
    } catch (err) {
      log({ ev: "worlds_poll_failed", err: String((err as Error).message).slice(0, 160) });
    }
    await new Promise((res) => setTimeout(res, 2_000));
  }
}

async function main(): Promise<void> {
  const args = process.argv.slice(2);
  const envFile = flag(args, "env") ?? process.env["HOUSE_ENV_FILE"];
  for (const f of (envFile ?? "").split(",").filter(Boolean)) process.loadEnvFile(f);
  const c = loadConfig();
  const cmd = args[0];
  if (cmd === "match") process.stdout.write(JSON.stringify(await runMatch(c, args), null, 1) + "\n");
  else if (cmd === "serve") await serve(c);
  else {
    process.stderr.write("usage: main.ts match|serve [--env file] …\n");
    process.exit(2);
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  main().catch((e: unknown) => {
    process.stderr.write(`fatal: ${String((e as Error).message ?? e)}\n`);
    process.exit(1);
  });
}
