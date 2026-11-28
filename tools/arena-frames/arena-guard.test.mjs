// ArenaGuard (arena-bridge.js), the 3D page's crash fallback (D3): an uncaught Unity error, a load that stops
// progressing, or a halted Unity loop send the page to /2d/ once; a hidden or frozen tab never does.
//   node --test tools/arena-frames/arena-guard.test.mjs
// The browser check of the same path (the real 3D build, a crash injected into the running instance) is in
// docs/proof/A6-spectator.md §7b.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { Guard } = require(join(here, '../../client-unity/Assets/WebGLTemplates/ArenaSpectate/arena-bridge.js'));

function rig(o = {}) {
  const calls = [];
  const clock = { t: 1_000_000 };
  const bridge = { lastDrainAt: 0, waiting: 0, pending() { return this.waiting; } };
  let visible = true;
  const g = new Guard({ to2d: (w) => calls.push(w), bridge, now: () => clock.t, visible: () => visible, ...o });
  const run = (ms, each) => { for (let i = 0; i < ms / 1000; i++) { clock.t += 1000; each?.(); g.check(); } };
  return { g, calls, clock, bridge, run, hide: (v) => { visible = !v; } };
}

test('an uncaught Unity error → 2D once, and no alert (the handler returns true)', () => {
  const { g, calls } = rig();
  g.onStarted();
  assert.equal(g.onUnityError('Uncaught undefined'), true);
  assert.equal(g.onUnityError('again'), true);
  assert.deepEqual(calls, ['crash']);
});

test('a healthy running view (Unity drains every frame) never falls back', () => {
  const { g, calls, clock, bridge, run } = rig();
  g.onStarted();
  run(10 * 60 * 1000, () => { bridge.waiting = 5; bridge.lastDrainAt = clock.t - 30; });
  assert.deepEqual(calls, []);
});

test('a halted loop (records wait, no drain for 15 s while visible) → stalled', () => {
  const { g, calls, clock, bridge, run } = rig();
  g.onStarted();
  run(5000, () => { bridge.waiting = 3; bridge.lastDrainAt = clock.t; });
  run(14000, () => { bridge.waiting = 40; });
  assert.deepEqual(calls, []);
  run(3000, () => { bridge.waiting = 60; });
  assert.deepEqual(calls, ['stalled']);
});

test('nothing waiting (an ended match, a quiet stream) is not a stall', () => {
  const { g, calls, run, bridge } = rig();
  g.onStarted();
  bridge.waiting = 0;
  run(120000);
  assert.deepEqual(calls, []);
});

test('a hidden tab (Unity stops drawing by design) and a frozen page (timers stop) never fall back', () => {
  const { g, calls, clock, bridge, run, hide } = rig();
  g.onStarted();
  bridge.lastDrainAt = clock.t;
  hide(true);
  run(5 * 60 * 1000, () => { bridge.waiting += 50; });
  hide(false);
  run(2000, () => { bridge.lastDrainAt = clock.t; }); // back: Unity drains again at once
  assert.deepEqual(calls, []);
  // frozen for 5 min: no check ran; the first check after unfreeze sees a gap and restarts the clock
  clock.t += 5 * 60 * 1000;
  g.check();
  run(3000, () => { bridge.lastDrainAt = clock.t; });
  assert.deepEqual(calls, []);
});

test('load: progress keeps it alive; 60 s with no progress before start → load-stalled', () => {
  const { g, calls, run } = rig();
  let p = 0;
  run(5 * 60 * 1000, () => { p = Math.min(0.89, p + 0.002); g.onProgress(p); }); // a slow cold load: 5 min, always moving
  assert.deepEqual(calls, []);
  run(61000);
  assert.deepEqual(calls, ['load-stalled']);
});
