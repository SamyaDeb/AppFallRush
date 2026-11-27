#!/usr/bin/env bash
# C1 hard bound (heavy, under the lock): cargo build-sbf of the rush-core sBPF check program, then
# tests/bound.rs: every step_slice(SLICE_WORK) call on the stall Worlds + the adversarial fixtures ≤ 1.0M CU, and
# CU ≤ 130 × metered work + the fixed allowance. Report: docs/proof/a1/c1/sbf-bound.txt (BOUND_OUT overrides).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
bash "$ROOT/scripts/heavy-lock.sh" c1-bound -- bash -c "
  cd '$ROOT/crates' && cargo build-sbf --manifest-path rush-core-sbf-check/Cargo.toml --sbf-out-dir target/deploy &&
  CARGO_BUILD_JOBS=2 cargo test --release -p rush-core-sbf-check --test bound -- --nocapture --test-threads 1"
