#!/usr/bin/env node
// Call-budget proof (doc 19 Phase H step 1): plays ONE player through a gateway's public API with the skill harness
// (skills/fall-rush-agent/harness/play-gateway.mjs) and measures every call it makes: count, latency, response bytes.
// Read-only use of our own public game API; no tokens needed (POST /v1/start mints the run's own apiKey).
//
//   node docs/arena/byte/tools/measure-budget.mjs [--base https://app.fallrush.fun] [--agent <agent.mjs>]
//        [--rounds full|final_only] [--out docs/arena/byte/budget-<date>.json]
//
// Also probes the watchUrl resolution: the spectator page uses the last path segment of /arena/<x> as the world it
// watches (/v1/watch/<x>), so we try GET-upgrade /v1/watch/<rid> and /v1/watch/<world id> once the run has started.
import { resolve, dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { writeFileSync } from 'node:fs';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, '..', '..', '..', '..');
const argv = process.argv.slice(2);
const opt = (k, d) => {
  const i = argv.indexOf(`--${k}`);
  return i >= 0 ? argv[i + 1] : d;
};
const base = opt('base', 'https://app.fallrush.fun').replace(/\/$/, '');
const agentFile = resolve(opt('agent', join(ROOT, 'skills/fall-rush-agent/templates/cautious.mjs')));
const rounds = opt('rounds', 'full');
const out = opt('out', '');
const UA = 'fall-rush-budget-probe/1.0';

const { playGateway } = await import(pathToFileURL(join(ROOT, 'skills/fall-rush-agent/harness/play-gateway.mjs')).href);
const agent = await import(pathToFileURL(agentFile).href);

const samples = []; // {method, path, ms, bytes, status, phase}
const fetchImpl = async (url, init = {}) => {
  const t0 = performance.now();
  const r = await fetch(url, { ...init, headers: { ...(init.headers ?? {}), 'user-agent': UA } });
  const buf = Buffer.from(await r.arrayBuffer());
  const ms = performance.now() - t0;
  const path = new URL(url).pathname;
  let phase = '';
  try {
    const j = JSON.parse(buf.toString('utf8'));
    phase = (j.state ?? j).phase ?? '';
  } catch {}
  samples.push({ method: init.method ?? 'GET', path, ms: Math.round(ms), bytes: buf.length, status: r.status, phase });
  return new Response(buf, { status: r.status, headers: r.headers });
};

/** Does /v1/watch/<id> accept a WebSocket for this id? (101 = yes; 404 = unknown world). */
async function watchProbe(id) {
  const u = `${base.replace(/^http/, 'ws')}/v1/watch/${encodeURIComponent(id)}`;
  return new Promise((res) => {
    let done = false;
    const fin = (v) => { if (!done) { done = true; try { ws.close(); } catch {} res(v); } };
    const ws = new WebSocket(u);
    ws.onopen = () => fin('open');
    ws.onerror = () => fin('refused');
    setTimeout(() => fin('timeout'), 8000);
  });
}

const started = new Date().toISOString();
let ids = {};
const log = (s) => {
  console.error(`[${new Date().toISOString().slice(11, 19)}] ${s}`);
  const m = /^world (\S+) rid (\S+)/.exec(s);
  if (m) ids = { world: m[1], rid: m[2] };
};
const t0 = Date.now();
const probes = {};
const probeTimer = setInterval(async () => {
  if (!ids.rid || probes.rid) return;
  const last = samples.at(-1);
  if (last && last.phase && last.phase !== 'lobby') {
    probes.rid = 'pending';
    probes.rid = await watchProbe(ids.rid);
    probes.world = await watchProbe(ids.world);
    console.error(`watch probe: /v1/watch/<rid> ${probes.rid}, /v1/watch/<world> ${probes.world}`);
  }
}, 2000);
probeTimer.unref();

const r = await playGateway(agent.default, { base, callsign: 'BudgetProbe', rounds, format: 'league', chaos: false, maxCalls: 400, log, fetchImpl });
clearInterval(probeTimer);

const q = (xs, p) => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length ? s[Math.min(s.length - 1, Math.ceil(p * s.length) - 1)] : 0;
};
const ms = samples.map((s) => s.ms);
const bytes = samples.map((s) => s.bytes);
const byKind = {};
for (const s of samples) {
  const k = `${s.method} ${s.path}`;
  byKind[k] = (byKind[k] ?? 0) + 1;
}
const nonWatch = samples.filter((s) => !(s.method === 'POST' && s.path === '/v1/act' && s.phase === 'spectating'));
const report = {
  started, base, agent: agentFile.replace(ROOT + '/', ''), rounds,
  minutes: +((Date.now() - t0) / 60000).toFixed(1),
  calls: samples.length, by_call: byKind,
  decisions: r.decisions, refusals: r.refusals, timeouts: r.timeouts, retries: r.retries,
  latency_ms: { p50: q(ms, 0.5), p95: q(ms, 0.95), max: Math.max(...ms) },
  latency_ms_excluding_watch_longpoll: { p95: q(nonWatch.map((s) => s.ms), 0.95), max: Math.max(...nonWatch.map((s) => s.ms)) },
  response_bytes: { p50: q(bytes, 0.5), p95: q(bytes, 0.95), max: Math.max(...bytes) },
  non_200: samples.filter((s) => s.status !== 200).length,
  result: r.result, ids, watch_probe: probes,
  limits: { calls: 400, call_s: 12, response_bytes: 65536 },
};
report.within = { calls: report.calls <= 400, latency: report.latency_ms.max <= 12000, bytes: report.response_bytes.max <= 65536 };
console.log(JSON.stringify(report, null, 1));
if (out) writeFileSync(out, JSON.stringify({ ...report, samples }, null, 1) + '\n');
