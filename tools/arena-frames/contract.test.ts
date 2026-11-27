// Contract test: every message of every recording (tools/arena-frames/rec/**/*.jsonl) through the spectator's
// parser, against frames.md's units and "Ordering guarantees". Violations are gateway findings: they are reported
// (and fail the test), never patched over in the client.
//   node --test tools/arena-frames/contract.test.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { WORLD_MIN_BYTES, b64bytes, decodeLids, parseMessage, worldPlayers, type Msg } from '../../web/app/src/pages/arena/frames.ts';

const here = fileURLToPath(new URL('.', import.meta.url));
const recDir = join(here, 'rec');
const files = (function walk(d: string): string[] { return readdirSync(d).flatMap((f) => { const p = join(d, f); return statSync(p).isDirectory() ? walk(p) : p.endsWith('.jsonl') ? [p] : []; }); })(recDir).sort();

test('there are recordings to check', () => { assert.ok(files.length >= 2, `found ${files.length}`); });

for (const file of files) {
  const name = relative(recDir, file);
  test(`contract: ${name}`, () => {
    // a recording may still be growing: ignore a torn last line
    const text = readFileSync(file, 'utf8');
    const raw = text.split('\n').filter(Boolean);
    const lines: { at: number; m: unknown; n: number }[] = [];
    raw.forEach((l, i) => { try { const o = JSON.parse(l); lines.push({ at: o.at, m: o.m, n: i + 1 }); } catch { if (i !== raw.length - 1 || text.endsWith('\n')) throw new Error(`${name}:${i + 1}: not JSON`); } });
    const v: string[] = [];
    const bad = (n: number, s: string) => { if (v.length < 25) v.push(`${name}:${n}: ${s}`); };
    const msgs: { m: Msg; n: number; at: number }[] = lines.map((l) => ({ m: parseMessage(l.m), n: l.n, at: l.at }));
    for (const { m, n } of msgs) if (m.t === 'invalid') bad(n, `invalid ${m.type}: ${m.reason}`);
    const unknown = msgs.filter((x) => x.m.t === 'unknown').map((x) => (x.m as { type: string }).type);
    // at: non-decreasing (record.mjs wall clock)
    for (let i = 1; i < lines.length; i++) if (lines[i].at < lines[i - 1].at) bad(lines[i].n, `at decreases (${lines[i - 1].at} → ${lines[i].at})`);

    // snapshot first; world_bytes ≥ 1910 B and its players = the frame at the snapshot's tick (when one was sent)
    const s0 = msgs[0]?.m;
    assert.equal(s0?.t, 'snapshot', `${name}: the first message is a snapshot`);
    const snaps = msgs.filter((x) => x.m.t === 'snapshot');
    for (const { m, n } of snaps) {
      if (m.t !== 'snapshot') continue;
      if (!m.world_bytes) { bad(n, 'snapshot without world_bytes'); continue; }
      const wb = b64bytes(m.world_bytes);
      if (wb.length < WORLD_MIN_BYTES) bad(n, `world_bytes ${wb.length} B < ${WORLD_MIN_BYTES}`);
      const wp = worldPlayers(wb);
      if (wp && wp.tick !== m.tick) bad(n, `snapshot.tick ${m.tick} ≠ World tick ${wp.tick}`);
      if (wp && wp.mapKey !== m.map_key) bad(n, `snapshot.map_key ${m.map_key} ≠ World map_key ${wp.mapKey}`);
      const f = msgs.find((x) => x.m.t === 'frame' && x.m.tick === m.tick)?.m;
      if (wp && f && f.t === 'frame' && JSON.stringify(wp.rows) !== JSON.stringify(f.p)) bad(n, `World players ≠ frame p at tick ${m.tick}`);
    }

    // frames: units + ordering
    let prevTick = -1, reloadedSince = false, round = 0;
    const lastFrameIdx = new Map<number, number>(), framesPerBeat = new Map<number, number>();
    const ticksPerRound = new Map<number, number[]>();
    msgs.forEach(({ m, n }, i) => {
      if (m.t === 'event' && m.kind === 'round_start') { round++; if (m.tick !== 0) bad(n, `round_start tick ${m.tick} (expected 0)`); }
      if (m.t === 'reload') reloadedSince = true;
      if (m.t !== 'frame') return;
      if (m.tick <= prevTick && !reloadedSince) bad(n, `frame.tick ${m.tick} after ${prevTick}: not strictly increasing within the connection`);
      reloadedSince = false;
      prevTick = m.tick;
      (ticksPerRound.get(round) ?? ticksPerRound.set(round, []).get(round)!).push(m.tick);
      lastFrameIdx.set(m.beat, i);
      framesPerBeat.set(m.beat, (framesPerBeat.get(m.beat) ?? 0) + 1);
      let ps = -1;
      for (const r of m.p) {
        if (r.length !== 7 || !r.every(Number.isInteger)) bad(n, `p row not 7 integers: ${JSON.stringify(r)}`);
        if (r[0] <= ps) bad(n, `p rows not in slot order (${ps} then ${r[0]})`);
        if (r[0] < 0 || r[0] > 11) bad(n, `slot ${r[0]}`);
        if (r[4] < 0 || r[4] > 255) bad(n, `yaw ${r[4]}`);
        if (Math.abs(r[1]) > 2e6 || Math.abs(r[2]) > 2e6 || Math.abs(r[3]) > 2e6) bad(n, `position out of range (mm?) ${JSON.stringify(r)}`);
        ps = r[0];
      }
      if (m.lids) { const ls = decodeLids(m.lids); if (ls.some((x) => x > 4)) bad(n, `lid nibble > 4: ${ls.join('')}`); }
    });
    // raw rows (before parsing) are 7 integers too: the parser cuts longer rows
    for (const l of lines) { const m = l.m as { t?: string; p?: unknown[][] }; if (m.t === 'frame') for (const r of m.p ?? []) if (!Array.isArray(r) || r.length !== 7) bad(l.n, `raw p row length ${Array.isArray(r) ? r.length : typeof r}`); }

    // for each beat with frames: a verify or reload follows its frames; its tick is the beat's last frame tick
    const lastBeat = Math.max(...framesPerBeat.keys());
    for (const [b, fi] of lastFrameIdx) {
      const j = msgs.findIndex((x, k) => k > fi && (x.m.t === 'verify' || x.m.t === 'reload') && x.m.beat === b);
      const before = msgs.findIndex((x, k) => k < fi && (x.m.t === 'verify' || x.m.t === 'reload') && x.m.beat === b);
      if (j < 0) { if (b !== lastBeat) bad(msgs[fi].n, `beat ${b}: no verify/reload after its frames${before >= 0 ? ` (one came BEFORE them, line ${msgs[before].n})` : ''}`); continue; }
      const vm = msgs[j].m as Extract<Msg, { t: 'verify' | 'reload' }>;
      const lf = msgs[fi].m as Extract<Msg, { t: 'frame' }>;
      if (vm.t === 'verify' && vm.tick !== lf.tick) bad(msgs[j].n, `verify(${b}).tick ${vm.tick} ≠ last frame tick ${lf.tick}`);
      if (vm.t === 'reload' && vm.tick > lf.tick) bad(msgs[j].n, `reload(${b}).tick ${vm.tick} after the beat's frames (${lf.tick})`);
    }
    // beat(b) (when sent) precedes beat b's frames
    for (const { m, n } of msgs) {
      if (m.t !== 'beat') continue;
      const first = msgs.findIndex((x) => x.m.t === 'frame' && x.m.beat === m.beat);
      if (first >= 0 && msgs[first].n < n) bad(n, `beat(${m.beat}) after its frames (line ${msgs[first].n})`);
      if (!(m.deadline_s >= 0)) bad(n, `deadline_s ${m.deadline_s}`);
    }
    // event / chain field sanity
    for (const { m, n } of msgs) {
      if (m.t === 'event' && m.kind !== 'round_start' && m.kind !== 'champion' && (m.a == null || (m.a > 11 && m.a !== 255))) bad(n, `event ${m.kind} actor ${m.a}`);
      if (m.t === 'chain' && (m.kind === 'commit' || m.kind === 'reveal') && (m.slot == null || m.beat == null)) bad(n, `chain ${m.kind} without slot/beat`);
    }

    const rounds = [...ticksPerRound.entries()].map(([r, t]) => `round epoch ${r}: ticks ${t[0]}..${t[t.length - 1]}`);
    // diagnostics for the report (node --test prints these)
    console.log(`# ${name}: ${msgs.length} msgs, ${framesPerBeat.size} beats with frames, unknown types: ${[...new Set(unknown)].join(',') || 'none'}; ${rounds.join('; ')}`);
    assert.deepEqual(v, [], `${name}: contract violations`);
  });
}
