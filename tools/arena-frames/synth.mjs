#!/usr/bin/env node
// Builds rec/synthetic-reload-pending.jsonl from rec/final-seed2.jsonl, deterministically, for the spectator's
// pending + reload paths (neither happens in a healthy recording):
//   - beat 6: frames pending:true; its verify moves after beat 7's frames (the chain check lands late);
//   - beat 9: a P0 `reload` at a tick INSIDE the beat (the frames after it were already sent and must be dropped),
//     replacing beat 9's verify; world_bytes = the snapshot's World (synthetic: the positions jump to it).
// Connection drops are not in the file: serve.mjs --drop-at-s does those.
//   node tools/arena-frames/synth.mjs [in.jsonl] [out.jsonl]
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const inp = process.argv[2] ?? join(here, 'rec/final-seed2.jsonl');
const out = process.argv[3] ?? join(here, 'rec/synthetic-reload-pending.jsonl');
const PENDING_BEAT = 6, RELOAD_BEAT = 9;

const lines = readFileSync(inp, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
const snap = lines[0].m;
if (snap.t !== 'snapshot') throw new Error('first line is not a snapshot');

const lastFrame = (b) => lines.reduce((k, l, i) => (l.m.t === 'frame' && l.m.beat === b ? i : k), -1);
const framesOf = (b) => lines.filter((l) => l.m.t === 'frame' && l.m.beat === b);

// 1. pending beat
for (const l of framesOf(PENDING_BEAT)) l.m.pending = true;
const vi = lines.findIndex((l) => l.m.t === 'verify' && l.m.beat === PENDING_BEAT);
if (vi < 0) throw new Error(`no verify for beat ${PENDING_BEAT}`);
const [pv] = lines.splice(vi, 1);
const after = lastFrame(PENDING_BEAT + 1);
pv.at = lines[after].at;
lines.splice(after + 1, 0, pv);

// 2. reload inside beat 9 (the middle tick), in place of its verify
const f9 = framesOf(RELOAD_BEAT);
if (f9.length < 2) throw new Error(`beat ${RELOAD_BEAT} has < 2 frames`);
const mid = f9[Math.floor(f9.length / 2)].m.tick;
const ri = lines.findIndex((l) => l.m.t === 'verify' && l.m.beat === RELOAD_BEAT);
if (ri < 0) throw new Error(`no verify for beat ${RELOAD_BEAT}`);
lines[ri] = { at: lines[ri].at, m: { t: 'reload', beat: RELOAD_BEAT, tick: mid, hash: 'synthetic0000000', world_bytes: snap.world_bytes, synthetic: true } };

writeFileSync(out, lines.map((l) => JSON.stringify(l)).join('\n') + '\n');
console.error(`synth: ${lines.length} lines → ${out} (beat ${PENDING_BEAT} pending, reload at beat ${RELOAD_BEAT} tick ${mid}, dropping ${f9.filter((l) => l.m.tick > mid).length} frames)`);
