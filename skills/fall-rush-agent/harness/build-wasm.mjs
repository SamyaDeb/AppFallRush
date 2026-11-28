#!/usr/bin/env node
// Builds the harness engine: rush-core-wasm with the `skill` feature (crates/rush-core-wasm/src/skill.rs), into its own
// target dir so the shipped rush_core.wasm (built without the feature) is never overwritten, then copies it to
// harness/rush_core_skill.wasm (git-ignored) and compares its sha256 with the pinned one (rush_core_skill.wasm.sha256).
//
//   node skills/fall-rush-agent/harness/build-wasm.mjs [--pin]      --pin rewrites the pinned sha256
//
// Needs Rust with the wasm32 target: `rustup target add wasm32-unknown-unknown`. About 10 s on a laptop.
// The binary is not committed: it is rebuilt from the same rush-core source the gateway and the program use. A sha256
// that differs from the pin means another rush-core or another toolchain; test/parity.test.mjs is the real check.
import { execFileSync } from 'node:child_process';
import { copyFileSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, '..', '..', '..');
const crates = join(ROOT, 'crates');
const targetDir = join(crates, 'target', 'skill');
const args = ['build', '--release', '-p', 'rush-core-wasm', '--features', 'skill', '--target', 'wasm32-unknown-unknown', '--target-dir', targetDir];
if (process.env.CARGO_NET_OFFLINE !== 'false') args.splice(1, 0, '--offline');
console.log(`cargo ${args.join(' ')}`);
execFileSync('cargo', args, { cwd: crates, stdio: 'inherit', env: { CARGO_BUILD_JOBS: '2', ...process.env } });
const built = join(targetDir, 'wasm32-unknown-unknown', 'release', 'rush_core_wasm.wasm');
const dest = join(HERE, 'rush_core_skill.wasm');
copyFileSync(built, dest);
const sha = createHash('sha256').update(readFileSync(dest)).digest('hex');
const pinFile = join(HERE, 'rush_core_skill.wasm.sha256');
if (process.argv.includes('--pin')) {
  writeFileSync(pinFile, `${sha}  rush_core_skill.wasm\n`);
  console.log(`pinned ${sha}`);
} else {
  const pin = existsSync(pinFile) ? readFileSync(pinFile, 'utf8').split(/\s+/)[0] : null;
  console.log(`${dest}\nsha256 ${sha} ${pin === sha ? '(= pinned)' : `(pinned ${pin ?? 'none'}: another rush-core or toolchain; run the tests)`}`);
}
