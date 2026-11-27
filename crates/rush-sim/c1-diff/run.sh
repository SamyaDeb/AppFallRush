#!/usr/bin/env bash
# C1 differential harness: builds the pre-C1 rush-core (git archive of OLD, default 54ea903) as `rush_core_old`
# next to the working tree's rush-core, both with the same diagnostic hooks (`bots/diag.rs`, copied into the old
# tree with the nav hooks of old-patch/nav-diag.rs), and runs c1-diff (see src/main.rs).
#   run.sh matches 1 24 | run.sh dumps <files> | run.sh fuzz 1000000 1
# Heavy runs go under the heavy lock (the caller wraps it). WORK (default: a temp dir) is deleted afterwards unless
# KEEP=1.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd)"
OLD="${OLD:-54ea903}"
WORK="${WORK:-$(mktemp -d)}"
mkdir -p "$WORK/old" "$WORK/h/src"
git -C "$REPO" archive "$OLD" crates/rush-core | tar -x -C "$WORK/old"
OC="$WORK/old/crates/rush-core"
# the old crate under another name, with the same hooks the new tree has
sed -i '' 's/^name = "rush-core"/name = "rush-core-old"/' "$OC/Cargo.toml"
sed -i '' 's/^version.workspace = true/version = "0.1.0"/; s/^edition.workspace = true/edition = "2021"/; s/^license.workspace = true//; s/^publish.workspace = true//' "$OC/Cargo.toml"
sed -i '' '/^\[dev-dependencies\]/,$d' "$OC/Cargo.toml"
cp "$REPO/crates/rush-core/src/bots/diag.rs" "$OC/src/bots/diag.rs"
cat "$HERE/old-patch/nav-diag.rs" >> "$OC/src/bots/nav.rs"
printf '\n#[doc(hidden)]\npub mod diag;\n' >> "$OC/src/bots/mod.rs"
cp "$HERE/src/main.rs" "$WORK/h/src/main.rs"
cat > "$WORK/h/Cargo.toml" <<TOML
[package]
name = "c1-diff"
version = "0.1.0"
edition = "2021"
publish = false
[workspace]
[dependencies]
rush-core = { path = "$REPO/crates/rush-core" }
rush-core-old = { path = "$OC" }
sha2 = "=0.10.9"
[profile.release]
opt-level = 3
overflow-checks = true
debug-assertions = true
TOML
cp "$REPO/crates/Cargo.lock" "$WORK/h/Cargo.lock" 2>/dev/null || true
# fuzz: a BlockPartyDash with every gate door closed for good (mode 0, open 10 ticks) so routes through doors are
# unusable (no shipped map has one); built with the working tree's rush-sim
python3 - "$REPO/maps/BlockPartyDash.mapjson" "$WORK/doors-closed.mapjson" <<'PY'
import json, sys
j = json.load(open(sys.argv[1]))
for var in j["hazards"]:
    for h in var:
        if h["type"] == 6:
            h["def"][9] = 10   # open_ticks
            h["def"][14] = 0   # mode
json.dump(j, open(sys.argv[2], "w"))
PY
( cd "$REPO/crates" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo run -q --release -p rush-sim -- mapblob build "$WORK/doors-closed.mapjson" "$WORK/doors-closed.mapblob" >/dev/null )
export EXTRA_MAP="$WORK/doors-closed.mapblob"
echo "c1-diff: old = $OLD ($(git -C "$REPO" rev-parse --short "$OLD")), new = $(git -C "$REPO" rev-parse --short HEAD)$(git -C "$REPO" diff --quiet HEAD -- crates/rush-core || echo '+dirty') rush-core"
( cd "$WORK/h" && CARGO_TARGET_DIR="$WORK/target" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release -q )
set +e
REPO="$REPO" "$WORK/target/release/c1-diff" "$@"
rc=$?
set -e
[ "${KEEP:-0}" = 1 ] || rm -rf "$WORK"
exit $rc
