#!/usr/bin/env node
// Unpacks the committed recordings (rec/*.jsonl.gz, gzip -9 -n) to rec/*.jsonl (gitignored), which the tests,
// serve.mjs and synth.mjs read. Re-run after pulling new recordings: `node tools/arena-frames/unpack.mjs`.
import { readdirSync, readFileSync, writeFileSync, existsSync, statSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
const rec = join(dirname(fileURLToPath(import.meta.url)), 'rec');
for (const f of readdirSync(rec).filter((f) => f.endsWith('.jsonl.gz'))) {
  const gz = join(rec, f), out = join(rec, f.slice(0, -3));
  if (existsSync(out) && statSync(out).mtimeMs >= statSync(gz).mtimeMs) continue;
  writeFileSync(out, gunzipSync(readFileSync(gz)));
  console.log('unpacked', f.slice(0, -3));
}
