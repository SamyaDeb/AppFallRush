// The views the harness hands an agent follow the gateway's StateView contract
// (services/arena-gateway/schema/stateview.json, PlayerView), so an agent tested here reads the same fields live.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { check } from './schema-lite.mjs';
import { loadEngine, LocalMatch } from '../harness/local-sim.mjs';
import { houseSeats } from '../harness/house-bots.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const SCHEMA_DIR = join(ROOT, 'services/arena-gateway/schema');
const schema = JSON.parse(readFileSync(join(SCHEMA_DIR, 'stateview.json'), 'utf8'));
const player = { $ref: '#/$defs/PlayerView' };

test('the checker accepts the committed examples and rejects extras', () => {
  for (const f of ['player-race.json', 'player-final.json']) {
    const x = JSON.parse(readFileSync(join(SCHEMA_DIR, 'examples', f), 'utf8'));
    assert.deepEqual(check(schema, player, x), [], f);
    assert.notDeepEqual(check(schema, player, { ...x, risk_score: 1 }), [], `${f} + extra field`);
    assert.notDeepEqual(check(schema, player, { ...x, you: { ...x.you, slot: 12 } }), [], `${f} slot 12`);
  }
});

for (const rounds of ['full', 'final_only']) {
  test(`every harness view is a valid PlayerView (${rounds})`, async () => {
    const e = await loadEngine();
    const seats = houseSeats('mixed');
    const bad = [];
    const modes = new Set();
    let n = 0;
    let max = 0;
    const inner = seats[0].decide;
    seats[0].decide = (v) => {
      n++;
      modes.add(v.mode);
      max = Math.max(max, JSON.stringify(v).length);
      const errs = check(schema, player, v);
      if (errs.length && bad.length < 5) bad.push({ beat: v.beat, errs });
      assert.equal(v.phase, 'decide');
      assert.ok(v.legal_intents.length > 1);
      return inner(v);
    };
    const m = new LocalMatch(e, { seats, seed: 'views', rounds });
    await m.play();
    assert.deepEqual(bad, []);
    assert.ok(n > 10, `${n} decisions`);
    assert.ok(max <= 64 * 1024, `largest view ${max} B > 64 KB (Byte's response limit)`);
    // views after the end, and of seats that are out
    for (let s = 0; s < 12; s++) assert.deepEqual(check(schema, player, m.view(s)), [], `seat ${s} at the end`);
    const end = m.view(0);
    assert.equal(end.status, 'finished');
    assert.equal(end.phase, 'ended');
    if (rounds === 'full') assert.ok(modes.size >= 2, [...modes].join(','));
    m.free();
  });
}
