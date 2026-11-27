#!/usr/bin/env bash
# Arena W3: builds the live-build identity baseline = the feature-off fall_rush.so of a given commit (default: the
# `arena` tip before W3's rebase), in THIS worktree (panic Locations embed source paths, so the baseline must be built
# at the same path as the W3 build it is compared with). Stashes local changes, detaches to the commit, builds,
# restores. Output: programs/target/baseline/fall_rush.so (+ .commit). Heavy: runs under scripts/heavy-lock.sh.
# Usage: bash scripts/w3-baseline.sh [commit]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REV="${1:-3638c6b}"
cd "$ROOT"
BR="$(git rev-parse --abbrev-ref HEAD)"
[ "$BR" != HEAD ] || { echo "detached HEAD: check out the W3 branch first"; exit 1; }
cp "$ROOT/scripts/heavy-lock.sh" /tmp/w3-heavy-lock.sh  # the script itself may not exist at REV
STASHED=0
if ! git diff --quiet || ! git diff --cached --quiet; then git stash push -q -m w3-baseline && STASHED=1; fi
restore() { git checkout -q "$BR"; [ "$STASHED" = 1 ] && git stash pop -q; echo "restored $BR (stash popped: $STASHED)"; }
trap restore EXIT
git checkout -q --detach "$REV"
bash /tmp/w3-heavy-lock.sh w3-baseline -- bash -c "
  set -euo pipefail
  cd '$ROOT/programs'
  CARGO_BUILD_JOBS=2 cargo build-sbf --manifest-path fall_rush/Cargo.toml --sbf-out-dir target/baseline-build
  mkdir -p target/baseline
  cp target/baseline-build/fall_rush.so target/baseline/fall_rush.so
  git -C '$ROOT' rev-parse HEAD > target/baseline/fall_rush.commit
  shasum -a 256 target/baseline/fall_rush.so; ls -l target/baseline/fall_rush.so | awk '{print \$5}'"
