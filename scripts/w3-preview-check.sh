#!/usr/bin/env bash
# Arena W3 Phase 1 gate: the W2 gateway's preview engine replays the gated LiteSVM matches (dumps written by
# crates/rush-core-sbf-check/tests/gated.rs into programs/target/w3-preview/) and must equal the chain at every gate.
# The gateway crate is used read-only from the arena-w2 worktree (env W2_GATEWAY to point elsewhere); the harness is
# generated in tools/arena-w3/target/preview-check (gitignored) with the gateway's own Cargo.lock, built offline.
# Usage: bash scripts/w3-preview-check.sh [dump ...]      (default: every dump)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GW="${W2_GATEWAY:-$ROOT/../fall-rush-arena-w2/services/arena-gateway}"
GW="$(cd "$GW" && pwd)"
CR="$ROOT/tools/arena-w3/target/preview-check"
mkdir -p "$CR/src"
cp "$ROOT/tools/arena-w3/preview-check/main.rs" "$CR/src/main.rs"
cp "$GW/Cargo.lock" "$CR/Cargo.lock"
cat > "$CR/Cargo.toml" <<TOML
[package]
name = "w3-preview-check"
version = "0.1.0"
edition = "2021"
publish = false
[workspace]
[dependencies]
arena-gateway = { path = "$GW" }
[profile.release]
debug = false
TOML
DUMPS=("$@")
[ ${#DUMPS[@]} -gt 0 ] || DUMPS=("$ROOT"/programs/target/w3-preview/*.bin)
echo "gateway: $GW @ $(git -C "$GW" rev-parse --short HEAD)"
bash "$ROOT/scripts/heavy-lock.sh" w3-preview -- bash -c "cd '$CR' && CARGO_BUILD_JOBS=2 cargo run --offline --release -q -- '$ROOT/maps' ${DUMPS[*]}"
