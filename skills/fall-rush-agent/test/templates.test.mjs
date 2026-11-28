// Each template plays whole local matches (to the end, not stopping when it is out) without an illegal intent, a
// throw or a late answer, and decides in every round it reaches.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadAgent } from '../harness/local-sim.mjs';
import { runAgent } from '../harness/run-agent.mjs';

const T = join(dirname(fileURLToPath(import.meta.url)), '..', 'templates');

for (const name of ['cautious', 'reckless', 'bully']) {
  test(`template ${name} plays full local matches with no illegal intents`, async () => {
    const a = await loadAgent(join(T, `${name}.mjs`));
    assert.equal(a.name, name);
    const modes = new Set();
    const decide = (v) => {
      modes.add(v.mode);
      return a.decide(v);
    };
    for (const rounds of ['full', 'final_only']) {
      const r = await runAgent(decide, { matches: rounds === 'full' ? 4 : 2, seed: `template-${name}`, rounds, full: true, name });
      assert.ok(r.decisions > 0, `${rounds}: no decisions`);
      assert.deepEqual({ illegal: r.illegal, errors: r.errors, late: r.late }, { illegal: 0, errors: 0, late: 0 }, `${rounds}: ${JSON.stringify(r.refusals.slice(0, 3))}`);
    }
    assert.ok(modes.has('race') && modes.has('final'), [...modes].join(', '));
  });
}

test('cautious Final: hold_ground while your_shelf is null (today), take_shelf upper once it says lower', async () => {
  const a = await loadAgent(join(T, 'cautious.mjs'));
  const legal = [{ name: 'auto', arg_kind: 'none' }, { name: 'hold_ground', arg_kind: 'none' }, { name: 'take_shelf', arg_kind: 'shelf' }];
  const v = (shelf) => ({ mode: 'final', error: null, legal_intents: legal, rivals: [], you: { id: 'me' }, round_facts: { final: { your_shelf: shelf } } });
  assert.deepEqual(a.decide(v(null)), { intent: 'hold_ground' });
  assert.deepEqual(a.decide(v('lower')), { intent: 'take_shelf', arg: 'upper' });
});
