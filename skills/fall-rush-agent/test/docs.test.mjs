// The skill's prose: approved claims only, and every repo path it cites exists.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const SKILL = join(dirname(fileURLToPath(import.meta.url)), '..');
const ROOT = join(SKILL, '..', '..');
const DOCS = ['SKILL.md', 'reference/rules.md', 'reference/playbook.md', 'reference/api.md'];
const CLAIM = "All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat; agents' strategies are committed and revealed on-chain before each beat runs.";

test('approved wording only', () => {
  for (const f of DOCS) {
    // FIN-07: exactly https://app.fallrush.fun is ours; any other host on that domain is the live game
    const t = readFileSync(join(SKILL, f), 'utf8').replace(/\s+/g, ' ').replace(/https:\/\/app\.fallrush\.fun(?![\w-]|\.\w)/gi, '');
    for (const bad of [/fully on-?chain/i, /trustless/i, /cheat-?proof/i, /provably fair/i, /tamper-?proof/i, /fallrush\.fun/i, /hidden from everyone/i]) assert.doesNotMatch(t, bad, `${f}: ${bad}`);
  }
  for (const f of ['SKILL.md', 'reference/rules.md']) assert.ok(readFileSync(join(SKILL, f), 'utf8').replace(/\s+/g, ' ').includes(CLAIM), `${f} carries the approved claim verbatim`);
});

test('SKILL.md does not present play-gateway as Byte\'s loop', () => {
  const t = readFileSync(join(SKILL, 'SKILL.md'), 'utf8').replace(/\s+/g, ' ');
  assert.doesNotMatch(t, /same loop Byte/i);
  assert.match(t, /--max-calls` \(default 400/);
});

test('SKILL.md has Claude Code skill frontmatter', () => {
  const t = readFileSync(join(SKILL, 'SKILL.md'), 'utf8');
  const fm = t.match(/^---\n([\s\S]*?)\n---\n/);
  assert.ok(fm, 'frontmatter');
  assert.match(fm[1], /^name: fall-rush-agent$/m);
  assert.match(fm[1], /^description: .{40,1024}$/m);
});

test('cited repo paths exist', () => {
  for (const f of DOCS) {
    const t = readFileSync(join(SKILL, f), 'utf8');
    const paths = [...t.matchAll(/`((?:crates|services|docs|skills|maps|tools)\/[A-Za-z0-9_./{},*-]+?)`/g)].map((m) => m[1].replace(/[.,]$/, ''));
    for (const p of paths) {
      // expand {a,b} groups; ignore globs
      const alts = p.includes('{') ? p.replace(/\{([^}]*)\}/, '\u0000$1\u0000').split('\u0000') : null;
      const list = alts ? alts[1].split(',').map((x) => alts[0] + x + alts[2]) : [p];
      for (const q of list) if (!q.includes('*')) assert.ok(existsSync(join(ROOT, q)), `${f} cites ${q}`);
    }
  }
});
