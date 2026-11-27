#!/usr/bin/env bash
# Phase 2 (E6): strict "live build unchanged" check. Replaces the line-number-masking scripts/w3-identity.py.
#
# The live (feature-off) program built from HEAD must be BYTE-IDENTICAL to the one built from the pre-Arena baseline
# commit (default 3638c6b = `arena` before W3, A3 §8.2). This holds because every Arena-only addition to a
# live-compiled file (lib.rs, sim.rs) sits on an existing line or after the last live line of the file, so no line
# number (panic Location, Anchor `source!()` in require!/error!) moves; gate.rs is not compiled in the live build.
#
# Same path for every build: cargo's package id of a path dependency contains its absolute path, which feeds
# `-C metadata` (symbol hashes, hence code layout). Identical sources built at two different paths give different
# .so files even with --remap-path-prefix (measured, A3 §12). So the trees are built one after the other in ONE source
# directory ($WORK/src) with ONE target directory; paths are also remapped. Nothing is normalised or masked.
#
# Self-test: a build of HEAD with ONE u32 constant argument changed (sim::CRANK_MAX_WORK 6000 → 6001, passed to
# `clamp` in `crank`) must differ: the checker rejects a changed constant. The baseline is built twice (first and
# last): the build is reproducible in this place.
#
# Usage: bash scripts/p2-identity.sh [baseline-commit]     Report: docs/proof/a3/identity-p2.txt (W3_OUT overrides)
# Heavy (4 cargo build-sbf): runs under scripts/heavy-lock.sh (unless P2_LOCKED=1: already under p2-suites.sh).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASE="${1:-3638c6b}"
OUT="${W3_OUT:-$ROOT/docs/proof/a3/identity-p2.txt}"
WORK="$ROOT/programs/target/identity"
HEAD_REV="$(git -C "$ROOT" rev-parse --short HEAD)$(git -C "$ROOT" diff --quiet HEAD -- programs crates/rush-core maps || echo +dirty)"
mkdir -p "$(dirname "$OUT")"
LOCK=(bash "$ROOT/scripts/heavy-lock.sh" p2-identity --)
[ "${P2_LOCKED:-0}" = 1 ] && LOCK=()
${LOCK[@]+"${LOCK[@]}"} bash -s -- "$ROOT" "$BASE" "$OUT" "$WORK" "$HEAD_REV" <<'SH'
set -euo pipefail
ROOT="$1"; BASE="$2"; OUT="$3"; WORK="$4"; HEAD_REV="$5"
rm -rf "$WORK"; mkdir -p "$WORK/src" "$WORK/out"
CORE_SWAP=0; git -C "$ROOT" diff --quiet "$BASE" HEAD -- crates/rush-core || CORE_SWAP=1
SRC="$WORK/src"
fill() {   # the tree of build $1 into $SRC (git archive: committed files only)
  rm -rf "$SRC"/programs "$SRC"/crates "$SRC"/maps
  local rev=HEAD; [ "$1" = base ] && rev="$BASE"
  git -C "$ROOT" archive "$rev" programs/fall_rush programs/Cargo.toml programs/Cargo.lock crates maps | tar -x -C "$SRC"
  # rush-core is the core session's, not the program's: when HEAD carries a newer rush-core (C1), the baseline is the
  # pre-Arena program source WITH HEAD's rush-core, so the check isolates what W3 / Phase 2 / W3c did to the program
  if [ "$1" = base ] && [ "$CORE_SWAP" = 1 ]; then
    rm -rf "$SRC/crates/rush-core"; git -C "$ROOT" archive HEAD crates/rush-core | tar -x -C "$SRC"
  fi
  if [ "$1" = mut ]; then
    grep -q 'pub const CRANK_MAX_WORK: u32 = 6000;' "$SRC/programs/fall_rush/src/sim.rs"
    sed -i '' 's/pub const CRANK_MAX_WORK: u32 = 6000;/pub const CRANK_MAX_WORK: u32 = 6001;/' "$SRC/programs/fall_rush/src/sim.rs"
  fi
}
build() {   # build $1, save as out/$2.so (extra cargo-build-sbf args after $2, e.g. --features localnet)
  local t="$1" o="$2"; shift 2
  fill "$t"
  ( cd "$SRC/programs" && \
    RUSTFLAGS="--remap-path-prefix=$SRC=/fallrush --remap-path-prefix=$HOME=/home" \
    CARGO_TARGET_DIR="$WORK/target" CARGO_BUILD_JOBS=2 \
    cargo build-sbf --manifest-path fall_rush/Cargo.toml --sbf-out-dir "$WORK/sbf" "$@" -- --locked >"$WORK/$o.build.log" 2>&1 ) || { tail -30 "$WORK/$o.build.log"; exit 1; }
  cp "$WORK/sbf/fall_rush.so" "$WORK/out/$o.so"
}
build base base-first
build cur cur
build mut mut
build base base
# the live id's local-stack build (`--features localnet`: the VRF test queue) must be unchanged too
build base base-localnet --features localnet
build cur cur-localnet --features localnet
{
  echo "# P2 strict identity (E6) $(date -u +%FT%TZ): baseline $BASE vs HEAD @ $HEAD_REV (git archive of both; feature off; one source path + one target dir; paths remapped; no masking)"
  if [ "$CORE_SWAP" = 1 ]; then echo "baseline = $BASE's programs/ + HEAD's crates/rush-core ($(git -C "$ROOT" log -1 --format=%h HEAD -- crates/rush-core): rush-core changed since $BASE)"; else echo "baseline = $BASE as is (rush-core unchanged since)"; fi
  for t in base-first cur mut base base-localnet cur-localnet; do echo "$t $(shasum -a 256 "$WORK/out/$t.so" | cut -d' ' -f1) $(stat -f %z "$WORK/out/$t.so") B"; done
  for t in base cur; do if strings "$WORK/out/$t.so" | grep -q "$WORK"; then echo "FAIL: $t embeds a build path"; fi; done
  if cmp -s "$WORK/out/base-first.so" "$WORK/out/base.so"; then echo "RESULT reproducible: baseline built twice (before and after the others) is byte-identical"; else echo "RESULT reproducible: NO (FAIL)"; fi
  if cmp -s "$WORK/out/base.so" "$WORK/out/cur.so"; then echo "RESULT live build: BYTE-IDENTICAL to the baseline"; else echo "RESULT live build: DIFFERENT (FAIL): $(cmp -l "$WORK/out/base.so" "$WORK/out/cur.so" | wc -l | tr -d ' ') bytes differ"; fi
  if cmp -s "$WORK/out/base-localnet.so" "$WORK/out/cur-localnet.so"; then echo "RESULT localnet build: BYTE-IDENTICAL to the baseline's"; else echo "RESULT localnet build: DIFFERENT (FAIL)"; fi
  if cmp -s "$WORK/out/cur.so" "$WORK/out/mut.so"; then echo "RESULT self-test: a changed u32 constant was NOT detected (FAIL)"; else echo "RESULT self-test: changed u32 constant (CRANK_MAX_WORK 6000 -> 6001) detected: $(cmp -l "$WORK/out/cur.so" "$WORK/out/mut.so" | wc -l | tr -d ' ') bytes differ"; fi
} | tee "$OUT"
rm -rf "$WORK/target" "$WORK/src" "$WORK/sbf"   # disk: keep only the .so files
grep -q 'live build: BYTE-IDENTICAL' "$OUT" && grep -q 'localnet build: BYTE-IDENTICAL' "$OUT" && grep -q 'self-test: changed' "$OUT" && grep -q 'reproducible: baseline' "$OUT" && ! grep -q FAIL "$OUT"
SH
