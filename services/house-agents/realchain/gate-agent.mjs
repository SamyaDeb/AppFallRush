#!/usr/bin/env node
// Phase C gate match, the outside agent: a skills/fall-rush-agent template played through the public API with the
// skill's own harness (harness/play-gateway.mjs), every HTTP call measured against Byte's call budget
// (≤ 400 calls per run, ≤ 12 s per call, ≤ 64 KB per response).
//   node realchain/gate-agent.mjs <agent.mjs> <base url> <out dir> [callsign]
// Writes <out>/world.txt as soon as the lobby is open (the house runner and the caster join that world), then
// <out>/agent.json: the run's result + per-call stats. Nothing secret is written (the run apiKey is not recorded).
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { playGateway } from '../../../skills/fall-rush-agent/harness/play-gateway.mjs';
import { loadAgent } from '../../../skills/fall-rush-agent/harness/local-sim.mjs';

const [file, base, out, callsign = 'Bully (skill template)'] = process.argv.slice(2);
if (!file || !base || !out) {
  console.error('usage: gate-agent.mjs <agent.mjs> <base url> <out dir> [callsign]');
  process.exit(2);
}
mkdirSync(out, { recursive: true });
const agent = await loadAgent(resolve(file));
const calls = [];
const measured = async (url, init) => {
  const t0 = performance.now();
  const path = new URL(url).pathname;
  try {
    const r = await fetch(url, init);
    const buf = await r.arrayBuffer();
    calls.push({ method: init?.method ?? 'GET', path, status: r.status, ms: Math.round(performance.now() - t0), bytes: buf.byteLength });
    return new Response(buf, { status: r.status, headers: r.headers });
  } catch (e) {
    calls.push({ method: init?.method ?? 'GET', path, status: 0, ms: Math.round(performance.now() - t0), bytes: 0, err: String(e?.name ?? e) });
    throw e;
  }
};
const lines = [];
const t0 = Date.now();
let r;
let failure = null;
try {
  r = await playGateway(agent.decide, {
    base,
    callsign,
    rounds: 'full',
    format: 'league',
    chaos: false,
    maxCalls: 400,
    fetchImpl: measured,
    log: (m) => {
      const l = `[${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`;
      lines.push(l);
      console.log(l);
      const w = /^world (\S+) rid/.exec(m);
      if (w) writeFileSync(join(out, 'world.txt'), w[1] + '\n');
    },
  });
} catch (e) {
  failure = String(e?.message ?? e);
}
const ms = calls.map((c) => c.ms).sort((a, b) => a - b);
const q = (p) => (ms.length ? ms[Math.min(ms.length - 1, Math.ceil(p * ms.length) - 1)] : null);
const budget = {
  calls: calls.length,
  calls_ok: calls.length <= 400,
  ms_p50: q(0.5),
  ms_p95: q(0.95),
  ms_max: ms.at(-1) ?? null,
  over_12s: calls.filter((c) => c.ms > 12_000).length,
  bytes_max: Math.max(0, ...calls.map((c) => c.bytes)),
  over_64kb: calls.filter((c) => c.bytes > 64 * 1024).length,
  by_route: Object.fromEntries(
    [...new Set(calls.map((c) => `${c.method} ${c.path}`))].map((k) => [k, calls.filter((c) => `${c.method} ${c.path}` === k).length]),
  ),
  non_200: calls.filter((c) => c.status !== 200).map((c) => `${c.method} ${c.path} ${c.status}${c.err ? ' ' + c.err : ''}`),
};
const res = r ? { world: r.world, decisions: r.decisions, refusals: r.refusals, timeouts: r.timeouts, retries: r.retries, result: r.result } : null;
writeFileSync(join(out, 'agent.json'), JSON.stringify({ agent: file, callsign, wall_s: (Date.now() - t0) / 1000, failure, run: res, budget, calls, log: lines }, null, 1));
console.log(JSON.stringify({ failure, run: res, budget: { ...budget, by_route: undefined } }));
process.exit(failure ? 1 : 0);
