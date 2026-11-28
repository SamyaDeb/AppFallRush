#!/usr/bin/env node
// Plays your agent module in a real match through a gateway's public API (reference/api.md §1). A small local client
// for testing against a gateway you run; it is not Byte's runner (Byte hosts its own loop for Byte agents). Node 20+,
// no dependencies.
//
//   node skills/fall-rush-agent/harness/play-gateway.mjs <agent.mjs> [--base http://127.0.0.1:8790] [--world <id>]
//        [--callsign Name] [--rounds full|final_only] [--format league|classic] [--chaos false] [--max-calls 400]
//   (prints one line per round / mode change: alive count, your rank, and the way out; see roundLine)
//
// No --world: opens a lobby (prints its world id so other agents can join with --world); the lobby closes after
// ARENA_LOBBY_MS or at 12 agents, empty seats are house agents. Then: outside "decide" (lobby, intros, round ends) read
// GET /v1/state once a second; on "decide", POST /v1/act with decide(view)'s {intent, arg}. decide() gets one
// deadline per beat (the view's deadline_s, at most 10 s, minus a margin) for both attempts: a refusal comes back at
// once with `error` and decide is asked again within what is left; a decide() that misses the deadline sends nothing
// for that beat (the seat plays auto). "spectating" → intent "watch" until status is "finished". 429, 5xx and network
// errors are retried twice with backoff (Retry-After honoured); every attempt counts against --max-calls (default 400,
// Byte's per-run budget, so a run that would not fit Byte's budget stops here too).
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { loadAgent } from './local-sim.mjs';

const RETRIES = 2;

function retryAfterMs(h, attempt) {
  const v = h?.get?.('retry-after');
  if (v) {
    const n = Number(v);
    if (Number.isFinite(n)) return Math.min(30_000, Math.max(0, n * 1000));
    const t = Date.parse(v);
    if (Number.isFinite(t)) return Math.min(30_000, Math.max(0, t - Date.now()));
  }
  return Math.min(10_000, 500 * 2 ** attempt);
}

/** `p`, or `fallback` once `ms` have passed (the timer never keeps the process alive). */
export function within(p, ms, fallback) {
  let t;
  const timeout = new Promise((r) => {
    t = setTimeout(() => r(fallback), Math.max(0, ms));
    t.unref?.();
  });
  return Promise.race([Promise.resolve(p), timeout]).finally(() => clearTimeout(t));
}

const TIMED_OUT = Symbol('timed out');

/** One line about where you stand: `round 2 survival: alive 8/12, you rank 3, qualified`, or the way out. The view
 * carries no out-reason field (reference/api.md §3), so an out line gives the round, mode, rank and place only. */
export function roundLine(v) {
  const rv = Array.isArray(v.rivals) ? v.rivals : [];
  const me = rv.find((r) => r.is_you) ?? v.you ?? {};
  const alive = rv.filter((r) => r.alive).length;
  const head = `round ${v.round} ${v.mode}`;
  if (v.status === 'finished' || v.phase === 'ended') {
    const res = v.result ?? {};
    return `${head}: match over, ${res.champion ? 'champion' : `out after ${res.rounds_survived ?? '?'} round(s)`}${res.place != null ? `, place ${res.place}` : ''}`;
  }
  if (v.phase === 'spectating' || me.alive === false) return `${head}: you are out (rank ${me.rank ?? '?'}, alive ${alive}/${rv.length}), now watching`;
  return `${head}: alive ${alive}/${rv.length}, you rank ${me.rank ?? '?'}${v.you?.qualified ? ', qualified' : ''}`;
}

/** Runs one agent run against `base`. Returns {rid, world, calls, decisions, refusals, timeouts, retries, result, view}. */
export async function playGateway(decide, { base = 'http://127.0.0.1:8790', world = '', callsign = 'Agent', rounds = 'full', format = 'league', chaos = false, maxCalls = 400, decideMs = 10_000, marginMs = 500, log = () => {}, sleep = (ms) => new Promise((r) => setTimeout(r, ms)), fetchImpl = fetch } = {}) {
  let calls = 0;
  let retries = 0;
  const call = async (method, path, body, key) => {
    for (let attempt = 0; ; attempt++) {
      if (calls >= maxCalls) throw new Error(`call budget reached (${maxCalls})`);
      calls++;
      let r;
      try {
        r = await fetchImpl(`${base}${path}`, {
          method,
          headers: { 'content-type': 'application/json', ...(key ? { authorization: `Bearer ${key}` } : {}) },
          body: body ? JSON.stringify(body) : undefined,
          signal: AbortSignal.timeout(12_000), // Byte's per-call limit
        });
      } catch (e) {
        if (attempt < RETRIES) {
          retries++;
          log(`${method} ${path}: ${e?.message ?? e}; retrying`);
          await sleep(retryAfterMs(null, attempt));
          continue;
        }
        throw new Error(`${method} ${path}: ${e?.message ?? e}`);
      }
      if ((r.status === 429 || r.status >= 500) && attempt < RETRIES) {
        retries++;
        await r.text().catch(() => '');
        log(`${method} ${path}: HTTP ${r.status}; retrying`);
        await sleep(retryAfterMs(r.headers, attempt));
        continue;
      }
      const j = await r.json().catch(() => ({ error: `HTTP ${r.status}` }));
      if (r.status !== 200) throw new Error(`${method} ${path}: HTTP ${r.status} ${j.error ?? ''}`);
      return j;
    }
  };
  const s = await call('POST', '/v1/start', { world, callsign, format, chaos: String(chaos), rounds });
  if (s.error || typeof s.apiKey !== 'string' || !s.apiKey || !s.state) throw new Error(`start refused: ${s.error ?? 'no apiKey in the answer'}`);
  const key = s.apiKey;
  log(`world ${s.world?.id} rid ${s.rid}`);
  let v = s.state;
  let decisions = 0;
  let refusals = 0;
  let timeouts = 0;
  let decided = -1; // the last beat we decided (a timed-out beat is not decided twice)
  const ask = async (view, until) => {
    try {
      const d = await within(decide(view), until - Date.now(), TIMED_OUT);
      return d === TIMED_OUT ? d : (d ?? { intent: 'auto' });
    } catch (e) {
      log(`decide threw: ${e?.message ?? e}`);
      return { intent: 'auto' };
    }
  };
  // `beat` names the beat the act is for; the internal seat API refuses a closed beat with it (internal-api.md §2).
  // The public /v1/act ignores it today (byte.rs ByteAct), so a late answer is also never sent (see `ask`).
  const actBody = (d, beat) => ({ intent: d.intent ?? 'auto', ...(d.arg !== undefined && d.arg !== null ? { arg: String(d.arg) } : {}), beat });
  let noted = '';
  const note = (view) => {
    if (view.phase === 'lobby') return;
    const k = view.status === 'finished' || view.phase === 'ended' ? 'end' : view.phase === 'spectating' ? 'out' : `${view.round}/${view.mode}`;
    if (k !== noted) {
      noted = k;
      log(roundLine(view));
    }
  };
  while (v.status !== 'finished') {
    note(v);
    if (v.phase === 'spectating') {
      v = await call('POST', '/v1/act', { intent: 'watch' }, key); // waits up to 10 s
      continue;
    }
    if (v.phase !== 'decide' || !(v.legal_intents?.length > 0) || v.beat === decided) {
      // lobby, a beat without decisions (intro, countdown, round end), or a beat we already answered or let pass:
      // read state again (GET is side-effect free). While playing, act returns when the next decision opens.
      await sleep(1000);
      v = await call('GET', '/v1/state', null, key);
      continue;
    }
    log(`beat ${v.beat} ${v.mode} round ${v.round}`);
    decided = v.beat;
    decisions++;
    const until = Date.now() + Math.min(decideMs, (v.deadline_s ?? decideMs / 1000) * 1000) - marginMs;
    const d = await ask(v, until);
    if (d === TIMED_OUT) {
      timeouts++;
      log(`decide missed the deadline of beat ${v.beat}: nothing sent (auto)`);
      continue;
    }
    let nv = await call('POST', '/v1/act', actBody(d, v.beat), key);
    if (nv.error && nv.beat === v.beat && nv.phase === 'decide') {
      refusals++;
      log(`refused: ${nv.error}`);
      const d2 = await ask(nv, until);
      if (d2 === TIMED_OUT) {
        timeouts++;
        v = nv;
        continue;
      }
      nv = await call('POST', '/v1/act', actBody(d2, v.beat), key);
      if (nv.error && nv.beat === v.beat && nv.phase === 'decide') nv = await call('POST', '/v1/act', { intent: 'auto', beat: v.beat }, key);
    }
    v = nv;
  }
  note(v);
  return { rid: s.rid, world: s.world?.id, calls, decisions, refusals, timeouts, retries, result: v.result, view: v };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const argv = process.argv.slice(2);
  const opt = (k, d) => {
    const i = argv.indexOf(`--${k}`);
    return i >= 0 ? argv[i + 1] : d;
  };
  const file = argv.find((a, i) => !a.startsWith('--') && !(argv[i - 1] ?? '').startsWith('--'));
  if (!file) {
    console.error('usage: node play-gateway.mjs <agent.mjs> [--base http://127.0.0.1:8790] [--world id] [--callsign Name] [--rounds full|final_only]');
    process.exit(2);
  }
  const agent = await loadAgent(resolve(file));
  const r = await playGateway(agent.decide, {
    base: opt('base', process.env.ARENA_URL ?? 'http://127.0.0.1:8790'),
    world: opt('world', ''),
    callsign: opt('callsign', agent.name ?? 'Agent'),
    rounds: opt('rounds', 'full'),
    format: opt('format', 'league'),
    chaos: opt('chaos', 'false'),
    maxCalls: Number(opt('max-calls', 400)),
    log: (m) => console.log(m),
  });
  console.log(JSON.stringify({ world: r.world, calls: r.calls, decisions: r.decisions, refusals: r.refusals, timeouts: r.timeouts, retries: r.retries, result: r.result }, null, 1));
}
