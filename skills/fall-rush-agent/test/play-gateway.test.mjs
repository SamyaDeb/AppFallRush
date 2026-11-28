// play-gateway.mjs drives the public API the way reference/api.md §1 describes: start, state outside decisions, act
// per decision (one correction after a refusal), watch while spectating, stop at "finished". A scripted fake gateway
// stands in for the real one (the live end-to-end run against services/arena-gateway is a separate check).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { playGateway, roundLine } from '../harness/play-gateway.mjs';

const legal = [{ name: 'auto', arg_kind: 'none' }, { name: 'take_route', arg_kind: 'route' }];
const view = (o) => ({ view: 'player', status: 'running', phase: 'decide', mode: 'race', beat: 0, legal_intents: legal, error: null, result: { champion: false, rounds_survived: 0 }, ...o });

test('start, lobby, decisions, a refusal, spectating, finished', async () => {
  const log = [];
  let beat = 0;
  let lobbyReads = 0;
  const srv = createServer((req, res) => {
    let b = '';
    req.on('data', (c) => (b += c));
    req.on('end', () => {
      const body = b ? JSON.parse(b) : null;
      log.push({ m: req.method, u: req.url, auth: req.headers.authorization ?? null, body });
      let out;
      if (req.url === '/v1/start') out = { apiKey: 'k1', rid: 'r-1-s0', world: { id: 'w-1' }, state: view({ phase: 'lobby', legal_intents: [] }) };
      else if (req.url === '/v1/state') out = lobbyReads++ < 1 ? view({ phase: 'lobby', legal_intents: [] }) : view({ beat });
      else if (body.intent === 'watch') out = view({ status: 'finished', phase: 'ended', legal_intents: [], result: { champion: false, rounds_survived: 1 } });
      else if (body.intent === 'take_route' && body.arg === 'sideways') out = view({ beat, error: 'take_route needs one of: fast, safe, left, right' });
      else {
        beat++;
        out = beat < 3 ? view({ beat }) : view({ beat, phase: 'spectating', legal_intents: [{ name: 'watch', arg_kind: 'none' }] });
      }
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify(out));
    });
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${srv.address().port}`;
  let n = 0;
  const decide = (v) => (v.error ? { intent: 'take_route', arg: 'safe' } : n++ === 1 ? { intent: 'take_route', arg: 'sideways' } : { intent: 'auto' });
  const r = await playGateway(decide, { base, callsign: 'Tester', rounds: 'final_only', sleep: async () => {} });
  srv.close();
  assert.deepEqual(log[0].body, { world: '', callsign: 'Tester', format: 'league', chaos: 'false', rounds: 'final_only' });
  assert.equal(log[0].auth, null);
  assert.ok(log.slice(1).every((x) => x.auth === 'Bearer k1'));
  const acts = log.filter((x) => x.u === '/v1/act').map((x) => x.body);
  assert.deepEqual(acts, [{ intent: 'auto', beat: 0 }, { intent: 'take_route', arg: 'sideways', beat: 1 }, { intent: 'take_route', arg: 'safe', beat: 1 }, { intent: 'auto', beat: 2 }, { intent: 'watch' }]);
  assert.equal(r.refusals, 1);
  assert.equal(r.decisions, 3);
  assert.equal(r.calls, log.length);
  assert.equal(r.result.rounds_survived, 1);
});

test('stops at the call budget', async () => {
  const srv = createServer((req, res) => {
    req.resume();
    req.on('end', () => {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify(req.url === '/v1/start' ? { apiKey: 'k', rid: 'r', world: { id: 'w' }, state: view({ phase: 'lobby', legal_intents: [] }) } : view({ phase: 'lobby', legal_intents: [] })));
    });
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  await assert.rejects(playGateway(() => ({ intent: 'auto' }), { base: `http://127.0.0.1:${srv.address().port}`, maxCalls: 5, sleep: async () => {} }), /call budget reached \(5\)/);
  srv.close();
});

/** A fake gateway from a handler (req, body, res) → JSON or undefined (the handler answered itself). */
async function fake(h) {
  const log = [];
  const srv = createServer((req, res) => {
    let b = '';
    req.on('data', (c) => (b += c));
    req.on('end', () => {
      const body = b ? JSON.parse(b) : null;
      log.push({ u: req.url, body });
      const out = h(req, body, res, log.length);
      if (out !== undefined) {
        res.writeHead(200, { 'content-type': 'application/json' });
        res.end(JSON.stringify(out));
      }
    });
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  return { base: `http://127.0.0.1:${srv.address().port}`, log, close: () => srv.close() };
}
const startOk = { apiKey: 'k', rid: 'r', world: { id: 'w' }, state: view({ status: 'finished', phase: 'ended', legal_intents: [] }) };

test('429 / 5xx / network errors are retried with backoff (Retry-After honoured), each attempt counted', async () => {
  const waits = [];
  const f = await fake((req, body, res, n) => {
    if (n === 1) {
      res.writeHead(503, { 'retry-after': '2', 'content-type': 'application/json' });
      return void res.end('{}');
    }
    if (n === 2) return void req.socket.destroy(); // a network error
    return startOk;
  });
  const r = await playGateway(() => ({ intent: 'auto' }), { base: f.base, sleep: async (ms) => waits.push(ms) });
  f.close();
  assert.equal(r.calls, 3);
  assert.equal(r.retries, 2);
  assert.equal(waits[0], 2000);
  assert.ok(waits[1] > 0);
});

test('retries stop after two; the budget counts them', async () => {
  const f = await fake((req, body, res) => {
    res.writeHead(429, { 'content-type': 'application/json' });
    res.end('{"error":"slow down"}');
  });
  await assert.rejects(playGateway(() => ({ intent: 'auto' }), { base: f.base, sleep: async () => {} }), /HTTP 429/);
  assert.equal(f.log.length, 3);
  await assert.rejects(playGateway(() => ({ intent: 'auto' }), { base: f.base, maxCalls: 2, sleep: async () => {} }), /call budget reached \(2\)/);
  f.close();
});

test('a refused or key-less start is an error', async () => {
  const f = await fake(() => ({ error: 'unknown or full world' }));
  await assert.rejects(playGateway(() => ({ intent: 'auto' }), { base: f.base, sleep: async () => {} }), /start refused: unknown or full world/);
  f.close();
});

test('a decide() past the deadline sends nothing for that beat; one deadline covers the retry', async () => {
  let reads = 0;
  const f = await fake((req, body) => {
    if (req.url === '/v1/start') return { apiKey: 'k', rid: 'r', world: { id: 'w' }, state: view({ beat: 4, deadline_s: 0.3 }) };
    if (req.url === '/v1/state') return reads++ < 1 ? view({ beat: 4, deadline_s: 0.1 }) : view({ status: 'finished', phase: 'ended', legal_intents: [] });
    return view({ beat: 5, deadline_s: 0.3 });
  });
  const r = await playGateway(() => new Promise(() => {}), { base: f.base, marginMs: 0, sleep: async () => {} });
  f.close();
  assert.equal(r.timeouts, 1);
  assert.equal(r.decisions, 1, 'beat 4 is not decided twice');
  assert.equal(f.log.filter((x) => x.u === '/v1/act').length, 0, 'no act for a missed beat');
});

test('roundLine: round summary, out line, match over', () => {
  const rivals = [{ is_you: true, alive: true, rank: 3 }, { alive: true, rank: 1 }, { alive: false, rank: 9 }];
  assert.equal(roundLine(view({ round: 2, mode: 'survival', rivals, you: { qualified: true } })), 'round 2 survival: alive 2/3, you rank 3, qualified');
  assert.match(roundLine(view({ round: 1, mode: 'race', phase: 'spectating', rivals: [{ is_you: true, alive: false, rank: 7 }] })), /round 1 race: you are out \(rank 7, alive 0\/1\), now watching/);
  assert.equal(roundLine(view({ round: 3, mode: 'skill', status: 'finished', phase: 'ended', result: { champion: false, rounds_survived: 2, place: 5 } })), 'round 3 skill: match over, out after 2 round(s), place 5');
});

test('the run logs one summary line per round and when you go out', async () => {
  const lines = [];
  let reads = 0;
  const f = await fake((req, body) => {
    const rivals = [{ is_you: true, alive: true, rank: 1 }];
    if (req.url === '/v1/start') return { apiKey: 'k', rid: 'r', world: { id: 'w' }, state: view({ beat: 1, round: 1, rivals }) };
    if (req.url === '/v1/state') return view({ beat: 1, round: 1, rivals });
    if (body.intent === 'watch') return view({ status: 'finished', phase: 'ended', legal_intents: [], round: 1, mode: 'race' });
    return view({ beat: 2, round: 1, phase: 'spectating', rivals: [{ is_you: true, alive: false, rank: 5 }], legal_intents: [{ name: 'watch', arg_kind: 'none' }] });
  });
  await playGateway(() => ({ intent: 'auto' }), { base: f.base, sleep: async () => {}, log: (m) => lines.push(m) });
  f.close();
  const sums = lines.filter((l) => l.startsWith('round '));
  assert.equal(sums.length, 3, sums.join('|'));
  assert.match(sums[0], /alive 1\/1, you rank 1/);
  assert.match(sums[1], /you are out/);
  assert.match(sums[2], /match over/);
});
