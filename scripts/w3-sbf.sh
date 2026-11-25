#!/usr/bin/env bash
# Arena W3 (heavy, under this repo's lock): builds the program twice from the same tree and runs the LiteSVM tests.
#   1. feature off  → programs/target/deploy/fall_rush.so; sha256 compared with programs/target/baseline/fall_rush.so
#      (the build of the tree before W3, same path) when that file exists: the live build must be the same program
#      (scripts/w3-identity.py: identical except the panic line numbers that inserted lines shift).
#   2. --features arena → programs/target/deploy/fall_rush_arena.so (program id from declare_id! under cfg(arena)).
#   3. tests: gated (+ any extra test names given as arguments, e.g. `ops parity`).
# Usage: bash scripts/w3-sbf.sh [test ...]      Env: W3_OUT (report file, default docs/proof/a3/sbf-w3.txt)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${W3_OUT:-$ROOT/docs/proof/a3/sbf-w3.txt}"
mkdir -p "$(dirname "$OUT")"
TESTS="--test gated"
for t in "$@"; do TESTS="$TESTS --test $t"; done
bash "$ROOT/scripts/heavy-lock.sh" w3-sbf -- bash -c "
  set -euo pipefail
  cd '$ROOT/programs'
  CARGO_BUILD_JOBS=2 cargo build-sbf --manifest-path fall_rush/Cargo.toml --sbf-out-dir target/deploy
  CARGO_BUILD_JOBS=2 cargo build-sbf --manifest-path fall_rush/Cargo.toml --features arena --sbf-out-dir target/arena
  cp target/arena/fall_rush.so target/deploy/fall_rush_arena.so
  {
    echo \"# W3 sBPF builds \$(date -u +%FT%TZ) @ \$(git -C '$ROOT' rev-parse --short HEAD)\$(git -C '$ROOT' diff --quiet || echo +dirty)\"
    shasum -a 256 target/deploy/fall_rush.so target/deploy/fall_rush_arena.so
    ls -l target/deploy/fall_rush.so target/deploy/fall_rush_arena.so | awk '{print \$5, \$9}'
    if [ -f target/baseline/fall_rush.so ]; then
      python3 '$ROOT/scripts/w3-identity.py' target/baseline/fall_rush.so target/deploy/fall_rush.so
    fi
  } | tee '$OUT'
  cd '$ROOT/crates' && CARGO_BUILD_JOBS=2 cargo test --offline --release -p rush-core-sbf-check $TESTS -- --nocapture --test-threads 1 2>&1 | tee -a '$OUT'"
