#!/usr/bin/env bash
# A10 / FIN-04 (c): AUTO identity vs 6a27a18, as docs/proof/A1-intents.md §0 — 24 full 12-bot director matches
# (seeds 1–12, whole tick and SLICE=2000, `rush-sim run --rate 30`), this tree vs the pre-Arena merge built side by
# side (git archive into a scratch dir, its own target dir cloned from crates/target). Both read this tree's maps/.
#   bash scripts/a10-auto-identity.sh [out.txt]      (takes the heavy lock for the old build)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASE="${A10_BASE:-6a27a18}"
OUT="${1:-/dev/stdout}"
TMP="${TMPDIR:-/tmp}/a10-auto-$BASE"
REV="$(git -C "$ROOT" rev-parse --short HEAD)"
if [ ! -x "$TMP/crates/target/release/rush-sim" ]; then
  rm -rf "$TMP"; mkdir -p "$TMP"
  git -C "$ROOT" archive "$BASE" crates maps | tar -x -C "$TMP"
  [ -d "$ROOT/crates/target" ] && cp -c -R "$ROOT/crates/target" "$TMP/crates/" 2>/dev/null || true
  bash "$ROOT/scripts/heavy-lock.sh" a10-auto-old -- bash -c "cd '$TMP/crates' && CARGO_BUILD_JOBS=2 cargo build --offline -q --release -p rush-sim"
fi
(cd "$ROOT/crates" && CARGO_BUILD_JOBS=2 cargo build --offline -q --release -p rush-sim)
NEW="$ROOT/crates/target/release/rush-sim"; OLD="$TMP/crates/target/release/rush-sim"
same=0; diff=0
{
  echo "# AUTO identity @ $REV vs $BASE: rush-sim run --rate 30 --maps $ROOT/maps, seeds 1-12, whole tick and SLICE=2000"
  for mode in whole slice; do
    for s in $(seq 1 12); do
      hex=$(printf '%x' "$s")
      if [ $mode = slice ]; then a=$(SLICE=2000 "$NEW" run --maps "$ROOT/maps" --seed "$hex" --rate 30); b=$(SLICE=2000 "$OLD" run --maps "$ROOT/maps" --seed "$hex" --rate 30)
      else a=$("$NEW" run --maps "$ROOT/maps" --seed "$hex" --rate 30); b=$("$OLD" run --maps "$ROOT/maps" --seed "$hex" --rate 30); fi
      if [ "$a" = "$b" ]; then same=$((same+1)); r=identical; else diff=$((diff+1)); r=DIFFERENT; fi
      echo "$mode seed $s: $r  $(echo "$a" | sed 's/.*"transcript":"\(................\).*/transcript \1…/')"
    done
  done
  echo "TOTAL: $same/24 identical, $diff different"
} | tee "$OUT"
[ "$diff" = 0 ]
