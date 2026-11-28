// run-agent: deterministic per seed, counts refusals, and the CLI prints the summary.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { runAgent } from '../harness/run-agent.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));

test('same seed, same results; illegal intents are counted and corrected once', async () => {
  const bad = (v) => (v.error ? { intent: 'auto' } : { intent: 'hunt', arg: 'nobody' }); // hunt is a Final intent
  const a = await runAgent(bad, { matches: 3, seed: 'det' });
  const b = await runAgent(bad, { matches: 3, seed: 'det' });
  assert.deepEqual(a, b);
  assert.ok(a.illegal > 0);
  // a refused act is answered at once with `error`, like POST /v1/act; the corrected auto is not illegal
  assert.equal(a.auto, a.decisions);
  assert.ok(a.refusals[0].error.startsWith('hunt is not legal in this round') || a.refusals[0].error.startsWith('hunt needs a rival id'));
  assert.equal(a.roundsSurvived.reduce((x, y) => x + y), 3);
});

test('a throwing or silent agent plays AUTO', async () => {
  const r = await runAgent(() => {
    throw new Error('boom');
  }, { matches: 1, seed: 'throw' });
  assert.equal(r.errors, r.decisions);
  assert.equal(r.auto, r.decisions);
});

test('CLI', () => {
  const out = execFileSync(process.execPath, [join(HERE, '../harness/run-agent.mjs'), join(HERE, '../templates/cautious.mjs'), '--matches', '2'], { encoding: 'utf8' });
  assert.match(out, /win rate/);
  assert.match(out, /mean rounds survived/);
  assert.match(out, /illegal intents +0 refused acts, in 0 decisions \(0\.0% of decisions\)/);
  assert.doesNotMatch(out, /each is one \/v1\/act call/);
  const j = JSON.parse(execFileSync(process.execPath, [join(HERE, '../harness/run-agent.mjs'), join(HERE, '../templates/bully.mjs'), '--matches', '1', '--rounds', 'final_only', '--json'], { encoding: 'utf8' }));
  assert.equal(j.matches, 1);
  assert.equal(j.rounds, 'final_only');
});

test('refused acts and refused decisions are counted apart', async () => {
  const twice = await runAgent(() => ({ intent: 'fly' }), { matches: 1, seed: 'twice' }); // refused, corrected badly
  assert.ok(twice.decisions > 0);
  assert.equal(twice.illegal, 2 * twice.decisions);
  assert.equal(twice.refusedDecisions, twice.decisions);
  assert.equal(twice.refusedRate, 1);
  const once = await runAgent((v) => (v.error ? { intent: 'auto' } : { intent: 'fly' }), { matches: 1, seed: 'twice' });
  assert.equal(once.illegal, once.decisions);
  assert.equal(once.refusedDecisions, once.decisions);
});
