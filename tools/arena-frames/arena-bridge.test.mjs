// arena-bridge.js (the WebGL data path) against serve.mjs: record format, reconnect + resume after a dropped socket
// (every frame reaches the drain side; duplicates only from the resume overlap, which ArenaStream drops by beat+tick),
// and compaction while nothing drains (a hidden tab).
//   node --test tools/arena-frames/arena-bridge.test.mjs   (needs `node tools/arena-frames/unpack.mjs` first)
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
import { readFileSync, existsSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { Bridge, classify } = require(join(here, '../../client-unity/Assets/WebGLTemplates/ArenaSpectate/arena-bridge.js'));
const FINAL = join(here, 'rec/final-seed2.jsonl');

/** Parses drained records back (the C# ArenaRecords format). */
function records(buf, n) {
  const dv = new DataView(buf.buffer, buf.byteOffset, n), out = [];
  for (let o = 0; o < n;) {
    const len = dv.getInt32(o, true), gen = dv.getInt32(o + 4, true), at = dv.getFloat64(o + 8, true);
    out.push({ gen, at, m: JSON.parse(new TextDecoder().decode(buf.subarray(o + 16, o + 16 + len))) });
    o += 16 + len;
  }
  return out;
}

function serve(args, port) {
  const p = spawn(process.execPath, [join(here, 'serve.mjs'), FINAL, '--port', String(port), ...args], { stdio: ['ignore', 'ignore', 'pipe'] });
  return new Promise((res) => p.stderr.on('data', (d) => { if (/on ws:/.test(String(d))) res(p); }));
}

test('classify: type and beat without a full parse', () => {
  assert.deepEqual(classify('{"beat":9,"hash":"x","ok":true,"t":"verify","tick":1}'), { t: 'verify', beat: 9 });
  assert.deepEqual(classify('{"t":"chain","kind":"settle","tx":"a"}'), { t: 'chain', beat: -1 });
});

test('drain: packed records, oldest first, −size when the next record does not fit', () => {
  const b = new Bridge({ WebSocket: class {} });
  b.push('{"t":"beat","beat":3}', 1);
  b.push('{"t":"verify","beat":3,"tick":90,"ok":true}', 1);
  assert.equal(b.lastBeat, 3);
  const small = new Uint8Array(10);
  assert.equal(b.drain(small, 100), -(16 + 21));
  const buf = new Uint8Array(4096);
  const n = b.drain(buf, 100);
  const r = records(buf, n);
  assert.deepEqual(r.map((x) => x.m.t), ['beat', 'verify']);
  assert.equal(r[0].gen, 1);
  assert.equal(b.pending(), 0);
});

test('compaction while undrained keeps every non-frame message and the last 10 beats of frames', () => {
  const b = new Bridge({ WebSocket: class {} });
  for (let beat = 0; beat < 120; beat++) {
    for (let k = 0; k < 60; k++) b.push(`{"t":"frame","tick":${beat * 60 + k},"beat":${beat},"p":[]}`, 1);
    b.push(`{"t":"verify","beat":${beat},"tick":${beat * 60 + 59},"ok":true}`, 1);
  }
  assert.ok(b.stats.compactions > 0);
  const buf = new Uint8Array(4 << 20);
  const r = records(buf, b.drain(buf, 1e9));
  const frames = r.filter((x) => x.m.t === 'frame'), verifies = r.filter((x) => x.m.t === 'verify');
  assert.equal(verifies.length, 120, 'every verify survives');
  assert.ok(frames.length < 120 * 60 && frames.at(-1).m.beat === 119, 'old frames compacted, the newest kept');
  // frames still in order
  for (let i = 1; i < frames.length; i++) assert.ok(frames[i].m.tick > frames[i - 1].m.tick);
});

test('real socket: a dropped connection reconnects with from_beat and loses no frame', { skip: !existsSync(FINAL) && 'run unpack.mjs', timeout: 120000 }, async () => {
  const port = 8830 + (process.pid % 50);
  const srv = await serve(['--speed', '40', '--drop-at-s', '3'], port);
  try {
    const b = new Bridge();
    b.connect(`ws://127.0.0.1:${port}/v1/watch/x`, -1);
    const got = [];
    const buf = new Uint8Array(1 << 20);
    const want = readFileSync(FINAL, 'utf8').trim().split('\n').map((l) => JSON.parse(l).m).filter((m) => m.t === 'frame');
    const t0 = Date.now();
    while (Date.now() - t0 < 100000) {
      await new Promise((r) => setTimeout(r, 100));
      const n = b.drain(buf, 1e6);
      if (n > 0) got.push(...records(buf, n));
      const keys = new Set(got.filter((x) => x.m.t === 'frame').map((x) => `${x.m.beat}:${x.m.tick}`));
      if (keys.size >= want.length) break;
    }
    b.close();
    const gens = new Set(got.map((x) => x.gen));
    assert.ok(gens.size >= 2, `reconnected (generations ${[...gens]})`);
    const keys = new Set(got.filter((x) => x.m.t === 'frame').map((x) => `${x.m.beat}:${x.m.tick}`));
    const missing = want.filter((m) => !keys.has(`${m.beat}:${m.tick}`));
    assert.equal(missing.length, 0, `missing ${missing.length} frames, first ${JSON.stringify(missing[0]?.tick)}`);
    assert.ok(b.stats.reconnects >= 1);
  } finally { srv.kill(); }
});
