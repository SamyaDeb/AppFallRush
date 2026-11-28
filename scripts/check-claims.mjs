#!/usr/bin/env node
// check-claims.mjs (doc 16 §5, doc 19 Phase I): the submission docs never use a banned claim.
//   node scripts/check-claims.mjs [file...]     (default: the files below)  → exit 0 only if none has a banned phrase
// Only the lines between `<!-- claims:ban-list -->` and `<!-- /claims:ban-list -->` are skipped (doc 16 lists the
// phrases there). A missing file, or a ban-list marker left open, is a failure. A self-test runs first.
// Run by scripts/light-suites.sh claims.
import { readFileSync, existsSync, readdirSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const FILES = [
  'docs/arena/16-SUBMISSION.md',
  'README.md',
  'PROOF.md',
  'skills/fall-rush-agent/SKILL.md',
  'skills/fall-rush-agent/reference/api.md',
  'skills/fall-rush-agent/reference/rules.md',
  'skills/fall-rush-agent/reference/playbook.md',
  // doc 19 Phase I: the submission checklists, video scripts and shot list
  ...(existsSync(join(ROOT, 'docs/arena/submission'))
    ? readdirSync(join(ROOT, 'docs/arena/submission')).filter((f) => f.endsWith('.md')).sort().map((f) => `docs/arena/submission/${f}`)
    : []),
];
export const BANNED = [
  ['fully on-chain', /fully[\s_-]*on[\s_-]*chain/i],
  ['trustless', /trust[\s_-]*less/i],
  ['cheat-proof', /cheat[\s_-]*proof/i],
  ['hidden from everyone', /hidden\s+from\s+every(one|body)/i],
  ['proof of human', /proof[\s_-]+of[\s_-]+human/i],
];
const OPEN = '<!-- claims:ban-list -->';
const CLOSE = '<!-- /claims:ban-list -->';

export function scan(text) {
  const hits = [];
  let inList = false;
  let openedAt = 0;
  text.split('\n').forEach((line, i) => {
    if (line.includes(OPEN)) { inList = true; openedAt = i + 1; return; }
    if (line.includes(CLOSE)) { inList = false; return; }
    if (inList) return;
    for (const [name, re] of BANNED) if (re.test(line)) hits.push({ line: i + 1, name, text: line.trim() });
  });
  if (inList) hits.push({ line: openedAt, name: 'unclosed ban-list marker', text: OPEN });
  return hits;
}

function selfTest() {
  const bad = ['It is Fully On-Chain.', 'a trustless game', 'cheat proof', 'hidden from everybody', 'proof-of-human'];
  for (const s of bad) if (scan(s).length !== 1) throw new Error(`self-test: missed "${s}"`);
  const ok = ['All four rounds are computed by our Solana program', 'a full on-chain match', 'trust model'];
  for (const s of ok) if (scan(s).length) throw new Error(`self-test: false hit on "${s}"`);
  if (scan(`${OPEN}\n- "trustless"\n${CLOSE}\nok`).length) throw new Error('self-test: ban-list block not skipped');
  if (scan(`${OPEN}\n- "trustless"\n${CLOSE}\ntrustless`).length !== 1) throw new Error('self-test: text after the block skipped');
  if (scan(`${OPEN}\nanything`).length !== 1) throw new Error('self-test: unclosed marker not reported');
}

if (import.meta.url === `file://${process.argv[1]}`) {
  selfTest();
  const files = process.argv.slice(2).length ? process.argv.slice(2) : FILES.map((f) => join(ROOT, f));
  let n = 0;
  for (const f of files) {
    const rel = relative(ROOT, f) || f;
    if (!existsSync(f)) { console.log(`check-claims: missing ${rel}`); n++; continue; }
    for (const h of scan(readFileSync(f, 'utf8'))) { console.log(`${rel}:${h.line}: "${h.name}": ${h.text}`); n++; }
  }
  console.log(n ? `check-claims: ${n} problem(s) in ${files.length} files` : `check-claims: ${files.length} files clean (${BANNED.length} phrases)`);
  process.exit(n ? 1 : 0);
}
