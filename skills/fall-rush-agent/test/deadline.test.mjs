// The local deadline: a decide() that never answers cannot stall a match, and the first answer and its correction
// share one per-beat deadline (as the gateway's decision window does).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { loadEngine, LocalMatch } from '../harness/local-sim.mjs';

const wait = (ms, x) => new Promise((r) => setTimeout(() => r(x), ms));

async function playUntilDecisions(m, n) {
  while (m.stats[0].decisions < n && !m.done()) await m.step();
}

test('a decide() that never resolves plays auto at the deadline', async () => {
  const e = await loadEngine();
  const m = new LocalMatch(e, { seats: [{ decide: () => new Promise(() => {}) }], seed: 'hang', deadlineMs: 20 });
  await playUntilDecisions(m, 3);
  assert.equal(m.stats[0].late, 3);
  assert.equal(m.stats[0].auto, 3);
  m.free();
});

test('the correction after a refusal gets only what is left of the same deadline', async () => {
  const e = await loadEngine();
  let calls = 0;
  const decide = (v) => (v.error ? wait(40, { intent: 'auto' }) : wait(40, { intent: 'hunt', arg: 'x' }).finally(() => calls++));
  const m = new LocalMatch(e, { seats: [{ decide }], seed: 'shared', deadlineMs: 60 });
  await playUntilDecisions(m, 2);
  assert.equal(m.stats[0].illegal, 2);
  assert.equal(m.stats[0].late, 2, 'each correction ran past the 60 ms beat deadline (40 + 40 ms)');
  m.free();
});
