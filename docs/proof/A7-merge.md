# A7: the merged base is green (doc 19 Phase A gate)

**Gate:** every suite green on `arena`, STATUS current, merged worktrees retired. **Met** on 2026-11-28.

## 1. Commits
- Program / heavy suites: **`d02e9df`** (clean). `git diff --stat d02e9df..e64f025 -- programs crates/rush-core
  crates/rush-core-sbf-check` is empty, so these results hold for `e64f025` too (only the gateway, the skill, scripts and
  docs changed in between).
- Light suites: **`e64f025`** (clean), `docs/proof/a7/light-suites.txt`.

## 2. Results

| Suite | Result | File |
|---|---|---|
| Builds | `fall_rush.so` 1,262,144 B (sha256 9794c65a…); `fall_rush_arena.so` 1,405,008 B (8f815709…), 94,992 B under `--max-len 1,500,000` | `a7/p2/builds.txt` |
| Identity (`p2-identity.sh`) | live build BYTE-IDENTICAL to baseline `3638c6b`; localnet build identical; baseline reproducible; self-test catches a 1-constant change | `a7/p2/identity.txt` |
| Mutants | every fix caught by its test | `a7/p2/mutants.txt` |
| Gated LiteSVM (arena build) | 38 passed, 0 failed, 2 ignored (diagnostics `heavy_slice_scan`, `stall_replay`: need env, labelled "not a pass"); W2 pins seeds 1–4 each passed in its own process | `a7/p2/gated.txt` |
| CU / tx sizes | commit 8,360, reveal 7,884, advance 38,751 CU; 6 commits per tx (1,182 B); 12 reveals 1,026 B | `a7/p2/cu.txt` |
| Upstream econ / p6 / harden | 8 / 4 / 1 on both builds (fixtures mpl_core.so 7e033fd2…, session_keys.so bc220991…, = A3's) | `a7/p2/upstream.txt` |
| `cargo test -p fall_rush` | 17 + 5 on both builds | `a7/p2/host.txt` |
| Preview replay | gateway preview = chain at the start + every gate of 15 dumps, 2,271 gates (gateway @ `61c4818`, a docs-only child of `d02e9df`) | `a7/p2/preview.txt`, `a7/p2/dumps.sha256` |
| `p1-check.sh` | tests, clippy `-D warnings`, float scan, vectors 10/10 native + WASM, no_std build: OK | (console; re-run any time) |
| `p1-check.sh --sbf` | vectors 10/10 sBPF = file hashes; econ/markets/receipt LiteSVM checks OK | `a7/p1-check-sbf.txt`, `a7/sbf/` |
| Light suites | core 94 (+2 ignored) + vectors 10/10 · gateway 73 · bridge 72 + typecheck · house agents 54 + typecheck · web 22 · frames 9 · C# core 73 · skill 33 · relay 23 | `a7/light-suites.txt` |

The vector-harness CU totals in `a7/sbf/` differ by ≤ 0.04 % from the committed A1 / P2 copies (same hashes, same
cases); the A1 / P2 files are left as they were at their own commits.

## 3. What the merge broke, and the fixes
1. `scripts/p2-suites.sh` in a fresh worktree: no `programs/target/` (the builds step died writing its log) and no
   gitignored devnet fixtures (5 W3c gated tests + all econ / p6 / harden failed). Fix `d02e9df`: create the dir,
   refuse before taking the lock when a fixture is missing (shown failing-first: exit 1 with the message).
2. `scripts/light-suites.sh` (new, `00978b6`): the skill suite needs its git-ignored, sha256-pinned harness wasm built
   first (`e64f025`); the relay suite needs `packages/chain/node_modules` (cloned from the mobile worktree, same
   `package.json`, nothing downloaded).
3. sBPF warning "a function call in method … overwrites values in the frame" (Phase B step 5): the two flagged
   methods, `rush_core::world::drops_case` and `rush_core::bots::intent::intents_case`, are host-only vector wrappers
   (callers: `rush-core/src/vectors.rs`, `rush-sim`) and are not linked into `fall_rush.so` (symbol table of the
   unstripped `deps/fall_rush.so`: 1,346 functions, neither present; `step_slice` and `drops::*` present).
   `scripts/sbf-frame-check.sh` (`904348c`) fails if a flagged method is ever linked (self-test with a linked symbol:
   exit 1). Harmless; nothing changed in rush-core.
4. The mobile "23/23 reflection runner" in the old STATUS was never committed; mobile's tests run as Unity EditMode
   (`scripts/m1-android-tests.sh`) in Phase G.

## 4. Brought in / retired
- `~/Downloads/cp-d2-bridge` uncommitted work (B1 authority lane, B5 undelegation wait, emulator rules, tests) was
  imported into `fin/b-bridge` and reviewed there (Phase B); the checkout itself is left untouched.
- Removed worktrees (clean and merged; branches kept): cp-b-program, cp-c-gateway, cp-d-bridge, cp-d-gwtest,
  cp-f-markets, cp-integ, cp-r5 (its git-ignored dry-run logs archived to `~/Downloads/fin-archive/cp-r5-r5logs`),
  w5-gw, w5-gw-req, w6-gw, then fin-g1-gateway and fin-c2-skill after their merges. Kept: worktrees with uncommitted
  work or keys (cp-a-core, cp-c2-gateway, fall-rush-arena-p2, fall-rush-arena-w3 with `tools/keeper/.keys/`), those
  not fully merged (arena-w2, arena-w5), arena-w6 (its serve processes were running), the mobile worktree (Unity cache).

## 5. Merged during Phase A (reviewed)
- `fin/g1-gateway` (G1, FIN-01): house seats carry the configured claim key; reviewed twice.
- `fin/c2-skill` (W8 agent skill): reviewed twice.
