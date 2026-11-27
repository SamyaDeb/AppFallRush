import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { chooseView, onContextLost } from './viewmode.ts';
import { BANNED, CLAIMS, UI, setCluster, shortTx } from './wording.ts';

test('view choice: ?view=2d, no WebGL, two context losses, no 3D build → 2D; else 3D', () => {
  const base = { param: null, webgl: true, contextLosses: 0, has3d: true };
  assert.deepEqual(chooseView(base), { view: '3d', reason: 'webgl' });
  assert.deepEqual(chooseView({ ...base, param: '2d' }), { view: '2d', reason: 'forced-2d' });
  assert.deepEqual(chooseView({ ...base, param: '2D', webgl: false }), { view: '2d', reason: 'forced-2d' });
  assert.deepEqual(chooseView({ ...base, webgl: false }), { view: '2d', reason: 'no-webgl' });
  assert.deepEqual(chooseView({ ...base, contextLosses: 1 }), { view: '3d', reason: 'webgl' });
  assert.deepEqual(chooseView({ ...base, contextLosses: 2 }), { view: '2d', reason: 'context-lost' });
  assert.deepEqual(chooseView({ ...base, param: '3d', webgl: false }), { view: '2d', reason: 'no-webgl' }, '?view=3d cannot force a missing WebGL');
  assert.deepEqual(chooseView({ ...base, has3d: false }), { view: '2d', reason: 'no-3d-build' });
});

test('context loss: reload once, then 2D', () => {
  assert.deepEqual(onContextLost(0), { losses: 1, action: 'reload' });
  assert.deepEqual(onContextLost(1), { losses: 2, action: 'fallback-2d' });
});

test('wording: approved strings, nothing banned anywhere in the page sources', () => {
  assert.equal(CLAIMS.verified(9, '5KxAbc'), 'Beat 9 ✓ on Solana · 5KxA…');
  assert.equal(CLAIMS.pending(9), 'Beat 9 · pending chain check');
  assert.equal(CLAIMS.unverified(9), 'Beat 9 · not verified separately');
  assert.equal(CLAIMS.corrected(9), 'Beat 9 · corrected from chain');
  assert.equal(CLAIMS.committed(10, 12), 'Beat 10 · 12 intents committed');
  assert.equal(CLAIMS.revealed(10, 12), 'Beat 10 · 12 revealed ✓');
  assert.equal(CLAIMS.deciding('4.2'), '🔒 intents committed before the beat · deciding 4.2 s');
  assert.equal(CLAIMS.settled('Zz9qwe'), 'Match settled on Solana · Zz9q…');
  // a mock-chain run never claims Solana
  assert.equal(CLAIMS.verified(9, 'mock:advance:39'), 'Beat 9 ✓ on the mock chain (test) · mock:adva…');
  assert.equal(CLAIMS.settled('mock:settle:7'), 'Match settled on the mock chain (test) · mock:sett…');
  assert.equal(CLAIMS.verified(9, null), 'Beat 9 ✓ checked');
  // a local validator / devnet run names its cluster; mock wins over the cluster
  setCluster('local');
  assert.equal(CLAIMS.verified(9, '5KxAbc'), 'Beat 9 ✓ on a local Solana test validator · 5KxA…');
  assert.equal(CLAIMS.verified(9, 'mock:advance:1'), 'Beat 9 ✓ on the mock chain (test) · mock:adva…');
  setCluster('devnet');
  assert.equal(CLAIMS.settled('Zz9qwe'), 'Match settled on Solana devnet · Zz9q…');
  setCluster('mainnet-typo');
  assert.equal(CLAIMS.verified(9, '5KxAbc'), 'Beat 9 ✓ on Solana · 5KxA…');
  assert.equal(CLAIMS.aborted, 'Match aborted on chain');
  assert.equal(CLAIMS.finePrint, 'Agents choose a strategy each beat; this view replays what the server and the chain decided.');
  assert.equal(shortTx('mock:advance:39'), 'mock:adva…');
  assert.equal(shortTx('mock:a:1'), 'mock:a:1');
  assert.equal(UI.roundCard(2, 'Goo Tower'), 'Round 2 · Goo Tower');
  for (const f of ['wording.ts', 'arena2d.ts', 'main.ts', 'playback.ts', 'index.html']) {
    const src = readFileSync(new URL(f, import.meta.url), 'utf8').toLowerCase();
    const code = f === 'wording.ts' ? src.slice(0, src.indexOf('export const banned')).replace(/^\/\/.*$/gm, '') : src;
    for (const b of BANNED) assert.ok(!code.includes(b), `${f} contains "${b}"`);
    assert.ok(!code.includes('fallrush.fun'), `${f}: no fallrush.fun links / branding`);
  }
  // no third-party requests from the page (Byte's iframe): no http(s) URLs in the markup / styles (fonts self-hosted)
  for (const f of ['index.html', 'arena.css']) assert.ok(!/https?:\/\//.test(readFileSync(new URL(f, import.meta.url), 'utf8')), `${f} loads a third-party URL`);
});
