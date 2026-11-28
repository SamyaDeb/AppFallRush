// reference/api.md is generated from the gateway's committed contract (scripts/gen-api.mjs). This fails when the
// committed file drifts from the generator's output, i.e. when the gateway schema, its Byte spec, its intents or the
// generator changed without `node skills/fall-rush-agent/scripts/gen-api.mjs`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { generate, OUT } from '../scripts/gen-api.mjs';
import { INTENTS } from '../harness/intents.mjs';

test('committed reference/api.md = generator output', () => {
  const want = generate();
  const have = readFileSync(OUT, 'utf8');
  assert.ok(have === want, 'reference/api.md is stale: run node skills/fall-rush-agent/scripts/gen-api.mjs');
});

test('api.md covers every intent and the public routes', () => {
  const md = generate();
  for (const i of INTENTS) assert.match(md, new RegExp(`\\| ${i.mode} \\| \`${i.name}\` \\| ${i.arg_kind} \\|`));
  for (const r of ['/v1/start', '/v1/act', '/v1/state']) assert.ok(md.includes(r), r);
  assert.match(md, /Bearer \{\{apiKey\}\}/);
});

test('gen-api --check', () => {
  const out = execFileSync(process.execPath, [new URL('../scripts/gen-api.mjs', import.meta.url).pathname, '--check'], { encoding: 'utf8' });
  assert.match(out, /current/);
});

test('api.md names no live-domain host but exactly https://app.fallrush.fun (FIN-07)', () => {
  const md = generate();
  assert.match(md, /`https:\/\/app\.fallrush\.fun`/);
  assert.doesNotMatch(md.replace(/https:\/\/app\.fallrush\.fun(?![\w-]|\.\w)/gi, ''), /fallrush\.fun/i);
  assert.match(md, /ARENA_PUBLIC_URL`?; ask the operator/);
  assert.match(md, /http:\/\/127\.0\.0\.1:8790/);
});
