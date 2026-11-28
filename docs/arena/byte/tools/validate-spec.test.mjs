// Fails if the Byte spec documents drift from the gateway's generator or break Byte's documented limits.
//   node --test docs/arena/byte/tools/validate-spec.test.mjs
// Live checks (the gateway serves the same api block; watch page headers): ARENA_LIVE=https://app.fallrush.fun
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { DOCS, FILES, LIMITS, check, drift, live, parseDoc, CLAIM } from './validate-spec.mjs';

const doc = (role) => readFileSync(join(DOCS, FILES[role]), 'utf8');
const mutate = (md, fn) => {
  const { json } = parseDoc(md);
  fn(json.api);
  return md.replace(/```json\n[\s\S]*?\n```/, '```json\n' + JSON.stringify(json, null, 2) + '\n```');
};

test('docs/arena/byte equals the gateway generator output', () => {
  assert.deepEqual(drift(), []);
});

for (const role of ['player', 'caster']) {
  test(`${role} document passes every Byte rule`, () => {
    assert.deepEqual(check(doc(role), role), []);
  });
}

test('the checker catches what Byte would reject or what we must never say', () => {
  const md = doc('player');
  const long = md.replace(CLAIM, CLAIM + ' ' + 'x'.repeat(LIMITS.proseUseful));
  assert.ok(check(long, 'player').some((x) => x.includes('useful')));
  assert.ok(check(md.replace(CLAIM, 'Fully on-chain and trustless.'), 'player').some((x) => x.includes('banned')));
  assert.ok(check(md.replace('house champion is operator-claimed', 'house champion'), 'player').some((x) => x.includes('operator-claimed')));
  assert.ok(check(mutate(md, (a) => (a.watchUrl = 'https://app.fallrush.fun/arena/{{gameId}}')), 'player').some((x) => x.includes('unsaved')));
  assert.ok(check(mutate(md, (a) => (a.watchUrl = 'http://app.fallrush.fun/arena/{{rid}}')), 'player').some((x) => x.includes('https')));
  assert.ok(check(mutate(md, (a) => (a.baseUrl = 'https://arena.example.invalid')), 'player').some((x) => x.includes('baseUrl')));
  assert.ok(check(mutate(md, (a) => (a.bets = Array.from({ length: 9 }, (_, i) => ({ id: `b${i}`, type: 'win' })))), 'player').some((x) => x.includes('at most 8')));
  assert.ok(check(mutate(md, (a) => (a.bets[0].path = 'x')), 'player').some((x) => x.includes('path only on reach')));
  assert.ok(check(mutate(md, (a) => a.multi.lobby.options.push(...Array.from({ length: 6 }, (_, i) => ({ name: `o${i}`, type: 'bool' })))), 'player').some((x) => x.includes('6 options')));
  assert.ok(check(mutate(md, (a) => (a.start.save.runId = 'rid')), 'player').some((x) => x.includes('runId')));
  assert.ok(check(mutate(md, (a) => (a.result.score.label = 'thirteen-char')), 'player').some((x) => x.includes('label')));
  assert.ok(check(mutate(md, (a) => delete a.multi.lobby), 'player').some((x) => x.includes('lobby')));
  assert.ok(check(mutate(md, (a) => (a.actions[0].params.intent.type = 'enum')), 'player').some((x) => x.includes('type enum')));
});

test('recorded call-budget runs fit Byte limits', () => {
  const runs = readdirSync(DOCS).filter((f) => /^budget-.*\.json$/.test(f));
  assert.ok(runs.length > 0, 'no budget-*.json measurement recorded (tools/measure-budget.mjs)');
  for (const f of runs) {
    const r = JSON.parse(readFileSync(join(DOCS, f), 'utf8'));
    assert.ok(r.calls <= LIMITS.calls, `${f}: ${r.calls} calls`);
    assert.ok(r.latency_ms.max <= LIMITS.callMs, `${f}: max latency ${r.latency_ms.max} ms`);
    assert.ok(r.response_bytes.max <= LIMITS.responseBytes, `${f}: max response ${r.response_bytes.max} B`);
    assert.ok(r.minutes <= LIMITS.runHours * 60, `${f}: ${r.minutes} min`);
    assert.equal(r.non_200, 0, `${f}: non-200 answers`);
  }
});

test('live gateway serves the same api block and an embeddable watch page', { skip: !process.env.ARENA_LIVE }, async () => {
  assert.deepEqual(await live(process.env.ARENA_LIVE.replace(/\/$/, '')), []);
});
