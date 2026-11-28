// harness/intents.mjs is a mirror: pin it to its Rust sources so a change there fails here.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as I from '../harness/intents.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const intentRs = readFileSync(join(ROOT, 'crates/rush-core/src/bots/intent.rs'), 'utf8');
const gatewayRs = readFileSync(join(ROOT, 'services/arena-gateway/src/intents.rs'), 'utf8');
const MODE = { RACE: 'race', SURVIVAL: 'survival', SKILL: 'skill', FINAL: 'final' };

test('codes, modes and rival targets match crates/rush-core/src/bots/intent.rs', () => {
  const block = intentRs.slice(intentRs.indexOf('pub mod code {'), intentRs.indexOf('}', intentRs.indexOf('pub mod code {')));
  const codes = [...block.matchAll(/pub const ([A-Z_]+): u8 = (\d+);/g)].map((m) => [m[1].toLowerCase(), Number(m[2])]).filter(([n]) => n !== 'auto');
  assert.deepEqual(codes, I.INTENTS.map((i) => [i.name, i.code]));
  const ranges = [...intentRs.matchAll(/(\d+)\.\.=(\d+) => Some\(mode::([A-Z]+)\)/g)].map((m) => [Number(m[1]), Number(m[2]), MODE[m[3]]]);
  assert.equal(ranges.length, 4);
  for (const i of I.INTENTS) assert.equal(ranges.find(([a, b]) => i.code >= a && i.code <= b)?.[2], i.mode, i.name);
  const rival = intentRs.match(/pub const fn targets_rival[\s\S]*?matches!\(c, ([^)]*)\)/)[1].split('|').map((s) => s.trim().replace('code::', '').toLowerCase());
  assert.deepEqual(I.INTENTS.filter((i) => i.arg_kind === 'rival').map((i) => i.name), rival);
});

test('arg kinds and words match services/arena-gateway/src/intents.rs', () => {
  const kinds = Object.fromEntries([...gatewayRs.matchAll(/code::([A-Z_]+) => ArgKind::([A-Za-z]+),/g)].map((m) => [m[1].toLowerCase(), m[2].toLowerCase()]));
  for (const i of I.INTENTS) assert.equal(i.arg_kind, i.arg_kind === 'rival' ? 'rival' : (kinds[i.name] ?? 'none'), i.name);
  for (const [k, v] of Object.entries({ REGIONS: I.REGIONS, ROUTES: I.ROUTES, SIDES: I.SIDES, SHELVES: I.SHELVES, STARS: I.STARS })) {
    const m = gatewayRs.match(new RegExp(`pub const ${k}: \\[&str; \\d+\\] = \\[([^\\]]*)\\]`));
    assert.deepEqual(JSON.parse(`[${m[1]}]`), v, k);
  }
});

test('parse refuses with the gateway sentences', () => {
  const ctx = { mode: 'race', slot: 0, rivalSlot: (id) => ({ a: 1, b: 2, me: 0 })[id], aliveIds: ['a', 'b'], valid: () => true };
  assert.deepEqual(I.parse(ctx, ' auto ', 'x'), { ok: true, intent: I.AUTO });
  assert.deepEqual(I.parse(ctx, 'take_route', 'SAFE'), { ok: true, intent: { code: 1, arg: 1 } });
  assert.deepEqual(I.parse(ctx, 'all_in', '{{arg}}'), { ok: true, intent: { code: 5, arg: -1 } });
  assert.deepEqual(I.parse(ctx, 'draft', 'b'), { ok: true, intent: { code: 2, arg: 2 } });
  assert.equal(I.parse(ctx, 'fly', null).error, 'unknown intent "fly"; legal now: auto, take_route, draft, block, patient, all_in');
  assert.equal(I.parse(ctx, 'hunt', 'a').error, 'hunt is not legal in this round; legal now: auto, take_route, draft, block, patient, all_in');
  assert.equal(I.parse(ctx, 'draft', 'me').error, 'draft needs a rival id; alive rivals: a, b');
  assert.equal(I.parse(ctx, 'draft', '').error, 'draft needs a rival id; alive rivals: a, b');
  assert.equal(I.parse(ctx, 'take_route', 3).error, 'take_route needs one of: fast, safe, left, right');
  assert.equal(I.parse({ ...ctx, valid: () => false }, 'block', 'a').error, 'block is not possible now; alive rivals: a, b');
  assert.equal(I.render({ code: 30, arg: 8 }, String), 'go_region CENTER');
  assert.equal(I.render({ code: 32, arg: 4 }, (s) => `seat-${s}`), 'hunt seat-4');
});

test('trim, case folding and numbers exactly as intents.rs / serde_json', () => {
  const ctx = { mode: 'race', slot: 0, rivalSlot: () => undefined, aliveIds: [], valid: () => true };
  // str::trim trims U+0085 (NEL) but not U+FEFF (BOM); JS String#trim does the opposite
  assert.deepEqual(I.parse(ctx, '\u0085auto', null), { ok: true, intent: I.AUTO });
  assert.equal(I.parse(ctx, '﻿all_in', null).ok, false);
  assert.deepEqual(I.parse(ctx, 'take_route', '\u0085safe\u0085'), { ok: true, intent: { code: 1, arg: 1 } });
  // eq_ignore_ascii_case: only ASCII folds (U+212A KELVIN SIGN lowercases to "k" in JS)
  assert.equal(I.eqIgnoreAsciiCase('k', 'K'), false);
  assert.equal(I.eqIgnoreAsciiCase('safe', 'SaFe'), true);
  // serde_json Number::to_string after parsing what JSON.stringify sent (same table as tests/skill_fixture.rs)
  for (const [v, t] of [[5, '5'], [-3, '-3'], [0.5, '0.5'], [1e21, '1e+21'], [1.5e-7, '1.5e-7'], [1e20, '1e+20'], [2e19, '2e+19'],
    [12345678901234567000, '12345678901234567000'], [1e16, '10000000000000000'], [0.000001, '1e-6'], [0.000012, '0.000012'],
    [1.5e300, '1.5e+300'], [123456789.125, '123456789.125'], [-2e19, '-2e+19']]) assert.equal(I.argText(v), t, String(v));
  assert.equal(I.argText(NaN), null);
  assert.equal(I.argText(true), 'true');
});
