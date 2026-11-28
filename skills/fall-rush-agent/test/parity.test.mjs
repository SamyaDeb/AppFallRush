// Harness = gateway preview. The fixtures are written by the gateway's own preview path
// (services/arena-gateway/tests/skill_fixture.rs: `Sim::new_match`, `intents::parse` on the gate World, `Sim::gate`,
// `Sim::run_beat`) and that test fails when they drift from the gateway. Here the harness replays the same text intents
// through its own parser and engine and must reproduce every beat: live seats, the parser's refusal sentences, the
// AUTO mask, the 24 record bytes applied, the beat's start tick and length, and the World hash after it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadEngine, LocalMatch } from '../harness/local-sim.mjs';

const FIX = join(dirname(fileURLToPath(import.meta.url)), 'fixtures');

for (const name of ['preview-full-seed7.json', 'preview-final-seed11.json']) {
  test(`harness reproduces the gateway preview: ${name}`, async () => {
    const f = JSON.parse(readFileSync(join(FIX, name), 'utf8'));
    const e = await loadEngine();
    let cur = null; // the fixture beat being replayed
    const seats = Array.from({ length: 12 }, (_, s) => ({
      id: `seat-${s}`,
      decide: () => {
        const x = cur.sent.find((t) => t[0] === s);
        assert.ok(x, `beat ${cur.beat}: the harness asked seat ${s}, the gateway did not`);
        return { intent: x[1], arg: x[2] };
      },
    }));
    const m = new LocalMatch(e, { seats, seed: f.seed, rounds: f.final_alive === null ? 'full' : 'final_only', retry: false });
    assert.equal(m.agentMask, f.agent_mask);
    for (const fb of f.beats) {
      cur = fb;
      assert.equal(m.done(), false, `beat ${fb.beat}: the harness match ended early`);
      assert.equal(m.raw(0).mode, fb.mode, `beat ${fb.beat}: round mode at the gate`);
      const b = await m.step();
      const at = `beat ${fb.beat}`;
      assert.equal(b.live, fb.live, `${at}: live seats`);
      assert.deepEqual(b.refused, fb.refused, `${at}: refusals`);
      assert.equal(b.auto, fb.auto, `${at}: auto mask`);
      assert.equal(b.records, fb.records, `${at}: intent records`);
      assert.equal(b.start_tick, fb.start_tick, `${at}: start tick`);
      assert.equal(b.ticks, fb.ticks, `${at}: ticks`);
      assert.equal(b.hash, fb.hash, `${at}: World hash`);
    }
    assert.equal(m.done(), true, 'the harness match is over where the gateway\'s is');
    const r = m.raw(0);
    assert.equal(m.hash(), f.end.hash);
    assert.equal(r.tick, f.end.tick);
    assert.equal(r.champion, f.end.champion);
    assert.equal(r.alive, f.end.alive);
    assert.deepEqual(r.players.map((p) => p.elim), f.end.elim);
    // the fixture exercises refusals and every round it should (decisions in each mode)
    const modes = new Set(f.beats.filter((b) => b.live !== 0).map((b) => b.mode));
    assert.deepEqual([...modes].sort(), f.final_alive === null ? ['final', 'race', 'skill', 'survival'] : ['final']);
    assert.ok(f.beats.some((b) => Object.keys(b.refused).length > 0));
    m.free();
  });
}
