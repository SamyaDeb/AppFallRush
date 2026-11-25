#!/usr/bin/env bash
# Arena W1 sBPF checks (heavy, under the lock): build the rush-core sBPF check program, run the golden + intent vector
# parity (tests/parity.rs) and the intents CU table (tests/intents.rs). Reports: docs/proof/a1/sbf-parity.txt,
# docs/proof/a1/sbf-intents-cu.md.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
bash "$ROOT/scripts/heavy-lock.sh" a1-sbf -- bash -c "
  cd '$ROOT/crates' && cargo build-sbf --manifest-path rush-core-sbf-check/Cargo.toml --sbf-out-dir target/deploy &&
  PARITY_OUT='$ROOT/docs/proof/a1/sbf-parity.txt' CARGO_BUILD_JOBS=2 cargo test --offline --release -p rush-core-sbf-check --test parity --test intents -- --nocapture --test-threads 1"
