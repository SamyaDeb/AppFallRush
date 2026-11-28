// node --test web/app/src/pages/arena/*.test.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { type Msg, type PRow, parseMessage } from './frames.ts';
import { Playback, interpolate, lerpYaw, type PFrame } from './playback.ts';

const frame = (beat: number, tick: number, p: PRow[] = [[0, tick * 100, 0, 0, 0, 1, 33]], pending = false): Msg => ({ t: 'frame', beat, tick, pending, p, lids: null });
const burst = (pb: Playback, beat: number, t0: number, n: number, now: number) => { for (let i = 0; i < n; i++) pb.ingest(frame(beat, t0 + i), now); };
const run = (pb: Playback, from: number, to: number, step = 1000 / 60) => { for (let t = from; t <= to + 1e-9; t += step) pb.advance(t); };
const snapshot = (over: Partial<Extract<Msg, { t: 'snapshot' }>> = {}): Msg => ({ t: 'snapshot', v: 1, world: 'w1', match: null, format: 'league', rounds: 'final_only', round: 4, round_name: 'Lid Flip (Final)', mode: 'final', map_key: 3, beat: 1, tick: 0, seats: [{ slot: 0, id: 'byte-1', name: 'Byte', kind: 'BYTE', color: 0, alive: true, out: false }], world_bytes: null, ...over });
function worldB64(tick: number, rows: PRow[], mapKey = 3): string {
  const b = new Uint8Array(2048), d = new DataView(b.buffer);
  b[0] = 2; d.setUint32(1, tick, true); b[7] = mapKey;
  for (const r of rows) { const o = 22 + r[0] * 115; d.setInt32(o, r[1], true); d.setInt32(o + 4, r[2], true); d.setInt32(o + 8, r[3], true); b[o + 24] = r[4]; b[o + 25] = r[5]; b[o + 33] = 1; b[o + 46] = r[6]; }
  return Buffer.from(b).toString('base64');
}

test('yaw interpolation takes the short way round the 256 wrap', () => {
  assert.equal(lerpYaw(250, 4, 0.5), 255);
  assert.equal(lerpYaw(4, 250, 0.5), 255, "same midpoint from either side");
  assert.equal(lerpYaw(4, 250, 0.25), 1.5);
  assert.equal(lerpYaw(10, 20, 0.5), 15);
  assert.equal(lerpYaw(0, 128, 0), 0);
  assert.ok(Math.abs(lerpYaw(255, 1, 0.25) - 255.5) < 1e-9);
});

test('positions interpolate between adjacent ticks; a respawn jump or a tick gap snaps', () => {
  const a: PFrame = { t: 'frame', beat: 1, tick: 10, pending: false, p: [[0, 0, 0, 0, 250, 1, 33], [1, 0, 0, 0, 0, 1, 33]], lids: null, epoch: 0 };
  const b: PFrame = { ...a, tick: 11, p: [[0, 1000, 200, -500, 6, 1, 33], [1, 9000, 0, 0, 0, 8, 33]] };
  const r = interpolate(a, b, 0.5);
  assert.deepEqual([r[0].x, r[0].y, r[0].z, r[0].yaw], [500, 100, -250, 0]);
  assert.equal(r[1].x, 9000, 'a > 4 m jump (respawn) snaps to the nearer frame');
  assert.equal(interpolate(a, { ...b, tick: 13 }, 0.5)[0].x, 0, 'non-adjacent ticks: no interpolation');
  assert.equal(interpolate(a, { ...b, epoch: 1 }, 0.5)[0].x, 0, 'another round epoch: no interpolation');
});

test('a burst of 60 frames plays at 30 ticks/s (≈2 s), not at arrival speed', () => {
  const pb = new Playback();
  pb.ingest(snapshot(), 0);
  burst(pb, 1, 100, 60, 0);
  pb.advance(0); // leaves the stall
  run(pb, 0, 1000);
  assert.ok(Math.abs(pb.pos - 30) <= 1.5, `after 1 s pos ≈ 30, got ${pb.pos}`);
  assert.equal(pb.speed, 1);
  const s = pb.sample()!;
  assert.ok(s.tick >= 129 && s.tick <= 131);
  run(pb, 1000, 2100);
  assert.equal(pb.pos, 59, 'holds at the newest frame (the live edge)');
  run(pb, 2100, 5000);
  assert.equal(pb.pos, 59, 'and waits there during the decision window');
  // the next beat's burst: playback continues from the live edge after a short buffer
  burst(pb, 2, 160, 60, 5000);
  run(pb, 5000, 6000);
  assert.ok(pb.sample()!.beat === 2 && pb.pos > 75 && pb.pos < 91, `beat 2 playing, pos ${pb.pos}`);
});

test('a trickling network is buffered: the clock waits for a few frames (or 150 ms) at the live edge', () => {
  const pb = new Playback();
  pb.ingest(frame(1, 1), 0);
  pb.ingest(frame(1, 2), 0);
  pb.advance(0); pb.advance(50);
  assert.equal(pb.pos, 0, 'two frames, 50 ms: still buffering');
  pb.advance(200); pb.advance(300);
  assert.ok(pb.pos > 0, 'after bufferMs it plays what it has');
});

test('more than ~1 beat behind: plays faster; after a long gap (background tab) jumps near live', () => {
  const pb = new Playback();
  burst(pb, 1, 0, 120, 0);
  pb.advance(0);
  run(pb, 0, 500);
  // three more beats arrive at once: ≥ 2 whole beats queued → catch-up speed
  burst(pb, 2, 120, 120, 500); burst(pb, 3, 240, 120, 500); burst(pb, 4, 360, 120, 500);
  pb.advance(520);
  assert.ok(pb.speed > 1, `catch-up speed, got ${pb.speed}`);
  run(pb, 520, 40000);
  assert.equal(pb.speed, 1);
  assert.equal(pb.sample()!.tick, 479, 'caught up to the newest frame');
  // the tab goes to the background: rAF stops, the socket keeps delivering 12 beats
  for (let b = 5; b < 17; b++) burst(pb, b, b * 120 - 120, 120, 41000 + b);
  assert.equal(new Set(pb.frames.map((f) => f.beat)).size, 10, 'the ring keeps 10 beats');
  const jumps = pb.jumps;
  pb.advance(300000); // 4+ minutes later: one advance
  assert.equal(pb.jumps, jumps + 1, 'jumped');
  assert.equal(pb.sample()!.beat, 16, 'to the newest beat');
  assert.ok(pb.behind() <= 120);
  // the events of the skipped beats fired without pops
  pb.takePops();
});

test('reload: drops the beat\'s frames after reload.tick, resyncs to the chain World, labels the beat', () => {
  const pb = new Playback();
  pb.ingest(snapshot(), 0);
  burst(pb, 9, 100, 60, 0); // ticks 100..159 (preview)
  pb.ingest({ t: 'verify', beat: 8, tick: 99, hash: 'x', ok: true, unverified: false }, 0);
  pb.advance(0); run(pb, 0, 1500); // ~45 frames in: past the reload tick
  assert.equal(pb.beatLabel(9), 'Beat 9 · pending chain check');
  const chainRows: PRow[] = [[0, 7777, 50, -3333, 64, 1, 33]];
  pb.ingest(parseMessage({ t: 'reload', beat: 9, tick: 130, hash: 'h', world_bytes: worldB64(130, chainRows) }), 1500);
  assert.equal(pb.frames.filter((f) => f.beat === 9 && f.tick > 130).length, 0, 'frames after the reload tick dropped');
  assert.equal(pb.frames[pb.frames.length - 1].tick, 130);
  assert.deepEqual(pb.frames[pb.frames.length - 1].p, chainRows, 'the frame at reload.tick carries the chain World');
  assert.equal(pb.dropped, 29);
  assert.equal(pb.sample()!.tick, 130, 'playhead clamped to the corrected frame');
  assert.equal(pb.beatLabel(9), 'Beat 9 · corrected from chain');
  assert.equal(pb.held?.from, 'reload');
  // the stream continues with the next beat from the chain World
  burst(pb, 10, 131, 30, 2000);
  run(pb, 2000, 3500);
  assert.equal(pb.sample()!.beat, 10);
  assert.equal(pb.beatLabel(9), 'Beat 9 · corrected from chain', 'a later verify never hides the correction');
});

test('pending frames are "pending chain check" until their verify; then "✓ on Solana · tx"', () => {
  const pb = new Playback();
  for (let i = 0; i < 30; i++) pb.ingest(frame(5, 200 + i, undefined, true), 0);
  assert.equal(pb.beatChain(5).pending, true);
  assert.equal(pb.beatLabel(5), 'Beat 5 · pending chain check');
  pb.ingest(parseMessage({ t: 'chain', kind: 'advance', beat: 5, tx: '5KxAbcdefgh' }), 10);
  assert.equal(pb.beatLabel(5), 'Beat 5 · pending chain check');
  pb.ingest(parseMessage({ t: 'verify', beat: 5, tick: 229, hash: 'x', ok: true }), 20);
  assert.equal(pb.beatLabel(5), 'Beat 5 ✓ on Solana · 5KxA…');
  pb.ingest(parseMessage({ t: 'chain', kind: 'advance', beat: 6, tx: 'mock:advance:39' }), 30);
  pb.ingest(parseMessage({ t: 'verify', beat: 6, tick: 259, hash: 'x', ok: true }), 30);
  assert.equal(pb.beatLabel(6), 'Beat 6 ✓ on the mock chain (test) · mock:adva…');
  pb.ingest(parseMessage({ t: 'verify', beat: 7, tick: 289, hash: 'x', ok: false, unverified: true }), 40);
  assert.equal(pb.beatLabel(7), 'Beat 7 · not verified separately');
  assert.equal(pb.beatState(7), 'unverified');
});

test('commit / reveal progress, the deciding countdown, settle and abort', () => {
  const pb = new Playback();
  burst(pb, 3, 0, 30, 0);
  pb.ingest(parseMessage({ t: 'beat', beat: 4, phase: 'decide', deadline_s: 10, thoughts: [{ slot: 0, text: 'NE lids' }] }), 1000);
  const d = pb.deciding(5200)!;
  assert.equal(d.beat, 4);
  assert.ok(Math.abs(d.left - 5.8) < 1e-9);
  for (let s = 0; s < 3; s++) pb.ingest(parseMessage({ t: 'chain', kind: 'commit', beat: 4, slot: s, tx: `c${s}` }), 1100);
  pb.ingest(parseMessage({ t: 'chain', kind: 'commit', beat: 4, slot: 2, tx: 'c2' }), 1100); // a resume re-send
  assert.equal(pb.progressLabel(3), 'Beat 4 · 3 intents committed');
  pb.ingest(parseMessage({ t: 'chain', kind: 'reveal', beat: 4, slot: 0, tx: 'r0' }), 1200);
  assert.equal(pb.progressLabel(3), 'Beat 4 · 1 revealed ✓');
  assert.equal(pb.progressLabel(4), null, 'once beat 4 is on screen its verify line replaces the progress');
  pb.ingest(frame(4, 30), 6000);
  assert.equal(pb.deciding(6000), null, 'frames arrived: the window closed');
  pb.ingest(parseMessage({ t: 'chain', kind: 'settle', tx: 'Zz9qwerty' }), 7000);
  assert.deepEqual(pb.settle, { tx: 'Zz9qwerty' });
  pb.ingest(parseMessage({ t: 'chain', kind: 'abort', tx: 'q' }), 7000);
  assert.equal(pb.aborted, true);
});

test('events fire when the playhead reaches their tick; duplicates from a resume are dropped', () => {
  const pb = new Playback();
  pb.ingest(snapshot({ map_key: 254, round: 0 }), 0);
  burst(pb, 1, 1, 30, 0);
  pb.ingest(parseMessage({ t: 'event', kind: 'round_start', map_key: 0, tick: 0 }), 0);
  burst(pb, 2, 31, 30, 0);
  pb.ingest(parseMessage({ t: 'event', kind: 'qualify', tick: 45, a: 0 }), 0);
  pb.ingest(parseMessage({ t: 'event', kind: 'qualify', tick: 45, a: 0 }), 0);
  pb.ingest(parseMessage({ t: 'event', kind: 'star', tick: 50, a: 0 }), 0);
  pb.ingest(parseMessage({ t: 'event', kind: 'round_end', tick: 60, a: 255 }), 0);
  assert.equal(pb.events.length, 4, 'the duplicate qualify was dropped');
  pb.advance(0); run(pb, 0, 900);
  assert.equal(pb.mapKeyOf(pb.sample()!.epoch), 254, 'the first beat is still the lobby');
  run(pb, 900, 1600);
  const s = pb.sample()!;
  assert.equal(pb.mapKeyOf(s.epoch), 0, 'Capsule Run once the playhead passed round_start');
  const pops = pb.takePops().map((e) => e.kind);
  assert.deepEqual(pops, ['round_start', 'qualify']);
  run(pb, 1600, 2500);
  assert.equal(pb.statsFor(s.epoch).stars[0], 1);
  assert.equal(pb.epochEnded(s.epoch), true);
});

test('unknown messages and fields never throw', () => {
  const pb = new Playback();
  // (v1.1 made `crown` a known type: one without a stage is invalid; `future_kind` stays unknown)
  for (const m of ['{"t":"future_kind","x":1}', '{"t":"crown","x":1}', '{"t":"market","odds":{"byte-1":2.4,"bad":"x"}}', 'nope', '{"t":"frame","tick":"x"}', '{"t":"event","kind":"chaos","tick":3,"a":1,"extra":[1]}', '{"t":"say","slot":1,"text":"hi"}', '{"t":"caster","action":"focus","focus":3}']) pb.ingest(parseMessage(m), 0);
  assert.equal(pb.unknown, 1);
  assert.equal(pb.invalid, 3);
  assert.deepEqual(pb.odds, { 'byte-1': 2.4 });
  assert.equal(pb.focus, 3);
  assert.equal(pb.says.length, 1);
});

test('a recorded Final plays end to end (every frame once, in order)', () => {
  const file = fileURLToPath(new URL('../../../../../tools/arena-frames/rec/final-seed2.jsonl', import.meta.url)); // committed as .gz: node tools/arena-frames/unpack.mjs
  const lines = readFileSync(file, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  const pb = new Playback({ maxBeats: 1000 });
  const ticks: number[] = [];
  let last = -1;
  const t0 = lines[0].at;
  for (const l of lines) {
    const now = l.at - t0;
    while (last + 33 < now) { last += 33; pb.advance(last); const s = pb.sample(); if (s && s.tick !== ticks[ticks.length - 1]) ticks.push(s.tick); }
    pb.ingest(parseMessage(l.m), now);
  }
  for (let i = 0; i < 4000 && pb.behind() > 0; i++) { last += 33; pb.advance(last); const s = pb.sample(); if (s && s.tick !== ticks[ticks.length - 1]) ticks.push(s.tick); }
  assert.equal(pb.invalid, 0);
  assert.equal(pb.frames.length, lines.filter((l) => l.m.t === 'frame').length);
  for (let i = 1; i < ticks.length; i++) assert.ok(ticks[i] > ticks[i - 1], 'ticks shown in order');
  const frames = lines.filter((l) => l.m.t === 'frame').map((l) => l.m);
  assert.equal(ticks[ticks.length - 1], frames[frames.length - 1].tick);
  const lastV = lines.filter((l) => l.m.t === 'verify').pop().m.beat;
  assert.equal(pb.beatLabel(lastV), `Beat ${lastV} ✓ on the mock chain (test) · mock:adva…`);
  assert.equal(pb.epochs.length, 1, 'one round');
  assert.equal(pb.mapKeyOf(0), 3, 'Lid Flip (the snapshot map, no round_start in the ring)');
  assert.equal(pb.champion?.slot, 2);
});

// ---------------------------------------------------------------- review 2 regressions
const rec = (f: string) => readFileSync(fileURLToPath(new URL(`../../../../../tools/arena-frames/rec/${f}`, import.meta.url)), 'utf8').trim().split('\n').map((l) => JSON.parse(l).m);
const feedAll = (pb: Playback, ms: unknown[], now: number) => { for (const m of ms) pb.ingest(parseMessage(JSON.stringify(m)), now); };

test('R1: a fresh connect in a new round\'s first decide window never labels the old round\'s frames with the new map', () => {
  // Final-only: the gateway is on Lid Flip (3); the ring's beat 1 is lobby frames, then round_start(3), then Lid Flip
  const pb = new Playback();
  const rows: PRow[] = [[0, 0, 0, 0, 0, 1, 33]];
  pb.ingest(snapshot({ beat: 2, map_key: 3, rounds: 'final_only' }), 0);
  for (let t = 10; t < 40; t++) pb.ingest(frame(1, t, rows), 0);
  assert.equal(pb.mapKeyOf(pb.frames[0].epoch), -1, 'before the evidence: unknown (no map art), not Lid Flip');
  pb.ingest(parseMessage({ t: 'event', tick: 0, kind: 'round_start', map_key: 3 }), 1);
  for (let t = 40; t < 60; t++) pb.ingest(frame(1, t, rows), 1);
  const maps = pb.frames.map((f) => pb.mapKeyOf(f.epoch));
  assert.deepEqual([...new Set(maps.slice(0, 30))], [254], 'frames before round_start: the lobby (Final-only order)');
  assert.deepEqual([...new Set(maps.slice(30))], [3], 'frames after it: Lid Flip');
  // the old code relabelled them mk − 1 = 2 ("Round 3 · Star Fountain")
  assert.ok(!maps.includes(2));
  // unknown format: the previous map is unknown → −1 (no art), never a guess
  const pb2 = new Playback();
  pb2.ingest(snapshot({ beat: 2, map_key: 1, rounds: '' }), 0);
  pb2.ingest(frame(1, 5, rows), 0);
  pb2.ingest(parseMessage({ t: 'event', tick: 0, kind: 'round_start', map_key: 1 }), 0);
  assert.equal(pb2.mapKeyOf(pb2.frames[0].epoch), -1);
});

test('R1: no round_start in the ring → the replayed frames are the snapshot\'s round (after the settle window)', () => {
  const pb = new Playback();
  pb.ingest(snapshot({ beat: 9, map_key: 3 }), 0);
  burst(pb, 8, 100, 60, 0);
  pb.advance(0); pb.advance(100); pb.advance(200);
  assert.equal(pb.pos, 0, 'the clock waits for the evidence (≤ settleMs)');
  pb.advance(350); run(pb, 350, 1500);
  assert.ok(pb.pos > 20);
  assert.equal(pb.mapKeyOf(pb.sample()!.epoch), 3);
  assert.equal(pb.epochs.length, 1);
});

test('R2: a resume across a round boundary keeps one epoch per round (no re-added events, places do not restart)', () => {
  const L = rec('league-seed1.jsonl');
  const iV = (b: number) => L.findIndex((m: { t: string; beat?: number }) => m.t === 'verify' && m.beat === b);
  const i64 = iV(64), i70 = iV(70);
  assert.ok(i64 > 0 && i70 > i64, 'the recording covers beats 64..70 (Capsule Run → Goo Tower)');
  // reference: no drop
  const ref = new Playback({ maxBeats: 1000 });
  feedAll(ref, L.slice(0, i70 + 1), 0);
  for (let t = 0; t < 400000; t += 100) ref.advance(t);
  // dropped after beat 64's verify; back once the server is in Goo Tower: snapshot(map 1) + the ring of beats ≥ 64
  const pb = new Playback({ maxBeats: 1000 });
  let now = 0;
  L.slice(0, i64 + 1).forEach((m: unknown, i: number) => { pb.ingest(parseMessage(JSON.stringify(m)), now); if (i % 50 === 0) pb.advance((now += 100)); });
  for (let k = 0; k < 3000; k++) pb.advance((now += 33));
  pb.ingest(parseMessage(JSON.stringify({ ...L[0], map_key: 1, beat: 71, round: 2, round_name: 'Goo Tower' })), now);
  let cur = 0;
  L.slice(1, i70 + 1).forEach((m: { t: string; beat?: number }) => { if (typeof m.beat === 'number' && m.t !== 'chain') cur = m.beat; const b = typeof m.beat === 'number' ? m.beat : cur; if (b >= 64) pb.ingest(parseMessage(JSON.stringify(m)), now); });
  for (let k = 0; k < 3000; k++) pb.advance((now += 33));
  assert.deepEqual(pb.epochs.map((e) => e.mapKey), [254, 0, 1], 'lobby, Capsule Run, Goo Tower: no split epoch');
  assert.deepEqual(pb.epochs.map((e) => e.mapKey), ref.epochs.map((e) => e.mapKey));
  assert.equal(pb.events.filter((e) => e.kind === 'round_end').length, 1);
  assert.deepEqual(pb.statsFor(1).places, ref.statsFor(1).places, 'Capsule Run finish places as without the drop');
  assert.equal(pb.events.length, ref.events.length, 'no event added twice');
  assert.equal(pb.mapKeyOf(pb.sample()!.epoch), 1);
});

test('R3: a replayed reload (resume from_beat = the reloaded beat) is a no-op: no rewind, no re-added preview frames', () => {
  const L = rec('final-seed2.jsonl');
  const snap = L[0], fr = L.find((m: { t: string }) => m.t === 'frame');
  const pb = new Playback();
  let now = 0;
  const ring: unknown[] = [];
  const pub = (m: unknown) => { ring.push(m); pb.ingest(parseMessage(JSON.stringify(m)), now); };
  const go = (ms: number) => { for (let t = 0; t < ms; t += 33) pb.advance((now += 33)); };
  pb.ingest(parseMessage(JSON.stringify(snap)), now);
  for (let t = 100; t < 160; t++) pub({ t: 'frame', beat: 5, tick: t, pending: false, p: fr.p });
  pub({ t: 'reload', beat: 5, tick: 150, hash: 'x', world_bytes: snap.world_bytes });
  pub({ t: 'beat', beat: 6, phase: 'decide', deadline_s: 8, thoughts: [] });
  go(4000);
  for (let t = 160; t < 220; t++) pub({ t: 'frame', beat: 6, tick: t, pending: false, p: fr.p });
  go(3000);
  const before = pb.sample()!, n = pb.frames.length;
  assert.deepEqual([before.beat, before.tick], [6, 219]);
  pb.ingest(parseMessage(JSON.stringify(snap)), now);
  for (const m of ring) pb.ingest(parseMessage(JSON.stringify(m)), now);
  go(500);
  const after = pb.sample()!;
  assert.deepEqual([after.beat, after.tick], [6, 219], 'no rewind');
  assert.equal(pb.frames.length, n, 'nothing dropped or re-added');
  assert.equal(pb.frames.filter((f) => f.beat === 5 && f.tick > 150).length, 0, 'beat 5 preview frames after the reload tick stay out');
  assert.equal(pb.beatLabel(5), 'Beat 5 · corrected from chain');
});
