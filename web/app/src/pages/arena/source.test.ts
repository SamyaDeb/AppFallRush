import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { FrameSource, backoff, streamUrl, withFromBeat, type WsLike } from './source.ts';
import { Playback } from './playback.ts';

const repo = fileURLToPath(new URL('../../../../../', import.meta.url));

test('stream URL: ?ws= / ?world= / the path; ws or wss by page protocol', () => {
  assert.deepEqual(streamUrl({ protocol: 'https:', host: 'watch.example', pathname: '/arena/w-123', search: '' }), { url: 'wss://watch.example/v1/watch/w-123', world: 'w-123' });
  assert.deepEqual(streamUrl({ protocol: 'http:', host: 'localhost:5178', pathname: '/', search: '?world=abc' }), { url: 'ws://localhost:5178/v1/watch/abc', world: 'abc' });
  assert.equal(streamUrl({ protocol: 'http:', host: 'h', pathname: '/', search: '?ws=ws://127.0.0.1:8797&world=x' }).url, 'ws://127.0.0.1:8797/v1/watch/x');
  assert.equal(streamUrl({ protocol: 'http:', host: 'h', pathname: '/', search: '?ws=' + encodeURIComponent('wss://gw/v1/watch/zz') }).url, 'wss://gw/v1/watch/zz');
  assert.equal(streamUrl({ protocol: 'http:', host: 'h', pathname: '/index.html', search: '' }).url, null);
  // hosted fallback: /2d/<world> (the '2d' segment is never the world) and the deploy's default gateway
  assert.deepEqual(streamUrl({ protocol: 'https:', host: 'watch.x', pathname: '/2d/', search: '?world=w-9' }, 'wss://arena.x'), { url: 'wss://arena.x/v1/watch/w-9', world: 'w-9' });
  assert.deepEqual(streamUrl({ protocol: 'https:', host: 'watch.x', pathname: '/2d/w-7', search: '' }, 'wss://arena.x'), { url: 'wss://arena.x/v1/watch/w-7', world: 'w-7' });
  assert.equal(streamUrl({ protocol: 'https:', host: 'watch.x', pathname: '/2d/', search: '' }).url, null);
  // a crafted ?ws= on the hosted page is ignored when the deploy names its gateway
  assert.equal(streamUrl({ protocol: 'https:', host: 'watch.x', pathname: '/', search: '?world=w-1&ws=wss://evil.example' }, 'wss://arena.x').url, 'wss://arena.x/v1/watch/w-1');
  assert.equal(withFromBeat('ws://a/v1/watch/x', 7), 'ws://a/v1/watch/x?from_beat=7');
  assert.equal(withFromBeat('ws://a/v1/watch/x?from_beat=2&k=1', 9), 'ws://a/v1/watch/x?from_beat=9&k=1');
});

test('backoff doubles from 250 ms and caps at 5 s', () => {
  assert.deepEqual([0, 1, 2, 3, 4, 5, 9].map((a) => backoff(a)), [250, 500, 1000, 2000, 4000, 5000, 5000]);
});

test('reconnects with ?from_beat=<last fully received beat> (in-memory socket)', () => {
  const made: Fake[] = [];
  class Fake implements WsLike { onopen: WsLike['onopen'] = null; onmessage: WsLike['onmessage'] = null; onclose: WsLike['onclose'] = null; onerror: WsLike['onerror'] = null; readyState = 0; url: string; constructor(u: string) { this.url = u; made.push(this); } close() { this.onclose?.({}); } }
  const timers: [() => void, number][] = [];
  const got: string[] = [];
  const src = new FrameSource({ url: 'ws://gw/v1/watch/w', WebSocket: Fake, onMessage: (m) => got.push(m.t), setTimeout: (f, ms) => { timers.push([f, ms]); return timers.length; } });
  src.start();
  assert.equal(made[0].url, 'ws://gw/v1/watch/w');
  const send = (m: unknown) => made[made.length - 1].onmessage!({ data: JSON.stringify(m) });
  made[0].onopen!({});
  send({ t: 'snapshot', world: 'w', beat: 3, tick: 0, map_key: 3, seats: [] });
  send({ t: 'frame', beat: 2, tick: 1, p: [] });
  send({ t: 'verify', beat: 2, tick: 1, ok: true, hash: '' });
  send({ t: 'frame', beat: 3, tick: 2, p: [] }); // beat 3 incomplete
  made[0].close();
  assert.equal(timers.length, 1);
  assert.equal(timers[0][1], 250);
  timers[0][0]();
  assert.equal(made[1].url, 'ws://gw/v1/watch/w?from_beat=2');
  made[1].close(); // fails again before any message: backs off further
  assert.equal(timers[1][1], 500);
  timers[1][0]();
  assert.equal(made[2].url, 'ws://gw/v1/watch/w?from_beat=2');
  assert.deepEqual(got, ['snapshot', 'frame', 'verify', 'frame']);
  src.stop();
});

test('resume after a drop: serve.mjs --drop-at-s, every frame exactly once', { timeout: 30000 }, async () => {
  const rec = `${repo}tools/arena-frames/rec/final-seed2.jsonl`; // real speed (531 s), replayed at 100×
  const want = readFileSync(rec, 'utf8').trim().split('\n').map((l) => JSON.parse(l).m).filter((m) => m.t === 'frame').map((m) => `${m.beat}:${m.tick}`);
  const port = 18797 + Math.floor(Math.random() * 1000);
  const srv = spawn(process.execPath, [`${repo}tools/arena-frames/serve.mjs`, rec, '--port', String(port), '--speed', '100', '--drop-at-s', '1.5'], { stdio: ['ignore', 'ignore', 'pipe'] });
  let log = '';
  srv.stderr.on('data', (d) => { log += d; });
  try {
    await new Promise<void>((res, rej) => { const t = setTimeout(() => rej(new Error('serve did not start: ' + log)), 5000); srv.stderr.on('data', () => { if (/on ws:/.test(log)) { clearTimeout(t); res(); } }); });
    const pb = new Playback({ maxBeats: 10000 });
    const statuses: string[] = [];
    let raw = 0;
    const src = new FrameSource({ url: `ws://127.0.0.1:${port}/v1/watch/test`, onMessage: (m) => { if (m.t === 'frame') raw++; pb.ingest(m, Date.now()); }, onStatus: (s, i) => statuses.push(`${s}:${i.fromBeat}`), baseMs: 100 });
    src.start();
    await new Promise<void>((res, rej) => {
      const t0 = Date.now();
      const iv = setInterval(() => { if (pb.frames.length >= want.length) { clearInterval(iv); res(); } else if (Date.now() - t0 > 20000) { clearInterval(iv); rej(new Error(`timeout: ${pb.frames.length}/${want.length} frames; ${statuses.join(' ')}`)); } }, 50);
    });
    src.stop();
    const got = pb.frames.map((f) => `${f.beat}:${f.tick}`);
    assert.ok(src.connects >= 2, `reconnected (${statuses.join(' ')})`);
    assert.ok(statuses.some((s) => /^reconnecting:\d+$/.test(s)), 'resumed from a beat');
    assert.ok(raw > want.length && pb.dupes > 0, `the resume re-sent frames (raw ${raw}, dupes ${pb.dupes})`);
    assert.equal(new Set(got).size, got.length, 'no duplicates');
    assert.deepEqual(got, want, 'no missing frames, in order');
  } finally { srv.kill(); }
});
