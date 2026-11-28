#!/usr/bin/env bash
# Phase 2 evidence runner (review E1-E7): every program suite at a CLEAN commit, reports tied to that commit.
#   bash scripts/p2-suites.sh            → docs/proof/a3/p2/<step>.txt (+ dumps/*.bin.gz, dumps.sha256)
# Refuses to run on a dirty tree (programs/, crates/, scripts/, tools/arena-*, maps/). Takes the heavy lock once.
# Steps: builds (off, arena, Magic stand-in) · strict identity (scripts/p2-identity.sh) · gated suite (all tests; the
# W2 pins run one seed per process so a stalled seed is reported, never hidden) · econ / p6 / harden on both builds ·
# cargo test -p fall_rush with and without `arena` · the W2 preview engine over every dump · dumps committed (gz).
# Env: P2_STEPS (default "build identity gated mutants cu upstream host preview dumps"), W2_GATEWAY (preview engine crate).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
if ! git diff --quiet HEAD -- programs crates scripts tools/arena-bridge tools/arena-w3 tools/keeper maps || [ -n "$(git ls-files --others --exclude-standard programs crates scripts tools/arena-bridge tools/arena-w3 maps)" ]; then
  echo "p2-suites: the tree is dirty; commit first (evidence must be tied to a commit)"; git status --short | head; exit 1
fi
REV="$(git rev-parse --short HEAD)"
OUT="${P2_DIR:-$ROOT/docs/proof/a3/p2}"   # P2_DIR: another report directory (e.g. a3/w3c for cp/e-settle)
mkdir -p "$OUT" "$ROOT/programs/target"   # programs/target: the build logs land there (absent in a fresh worktree)
# the econ / p6 / W3c gated tests load devnet program dumps (gitignored): fail before taking the lock, not 40 min in
for f in mpl_core.so session_keys.so; do
  [ -f "$ROOT/crates/rush-core-sbf-check/tests/fixtures/$f" ] || { echo "p2-suites: fixture $f missing: bash scripts/p4-fixtures.sh (or copy from a worktree that has it; check the sha256 in docs/proof/a3/p2/upstream.txt)"; exit 1; }
done
STEPS="${P2_STEPS:-build identity gated mutants cu upstream host preview dumps}"
export P2_REV="$REV" P2_OUT="$OUT" P2_STEPS="$STEPS"
exec bash "$ROOT/scripts/heavy-lock.sh" p2-suites -- bash -c '
set -uo pipefail
ROOT="$1"; cd "$ROOT"
hdr() { echo "# $1 $(date -u +%FT%TZ) @ $P2_REV (clean)"; }
has() { case " $P2_STEPS " in *" $1 "*) return 0;; *) return 1;; esac; }
T="cargo test --offline --release -p rush-core-sbf-check"
if has build; then
  { hdr "builds"
    cd programs
    CARGO_BUILD_JOBS=2 cargo build-sbf --manifest-path fall_rush/Cargo.toml --sbf-out-dir target/deploy >$ROOT/programs/target/p2-b1.log 2>&1 || { tail -30 $ROOT/programs/target/p2-b1.log; exit 1; }
    CARGO_BUILD_JOBS=2 cargo build-sbf --manifest-path fall_rush/Cargo.toml --features arena --sbf-out-dir target/arena >$ROOT/programs/target/p2-b2.log 2>&1 || { tail -30 $ROOT/programs/target/p2-b2.log; exit 1; }
    cp target/arena/fall_rush.so target/deploy/fall_rush_arena.so
    shasum -a 256 target/deploy/fall_rush.so target/deploy/fall_rush_arena.so | sed "s|  .*/|  |"
    for f in target/deploy/fall_rush.so target/deploy/fall_rush_arena.so; do echo "$(basename $f) $(stat -f %z $f) B (max-len 1,500,000: $((1500000 - $(stat -f %z $f))) B left)"; done
    cd ../crates && CARGO_BUILD_JOBS=2 cargo build-sbf --manifest-path rush-core-sbf-check/Cargo.toml --sbf-out-dir target/deploy >$ROOT/programs/target/p2-b3.log 2>&1 || { tail -20 $ROOT/programs/target/p2-b3.log; exit 1; }
    echo "Magic stand-in (econ): rush_core_sbf_check.so $(shasum -a 256 target/deploy/rush_core_sbf_check.so | cut -c1-16)"
  } 2>&1 | tee "$P2_OUT/builds.txt"
fi
if has identity; then P2_LOCKED=1 W3_OUT="$P2_OUT/identity.txt" bash scripts/p2-identity.sh; fi
if has mutants; then P2_LOCKED=1 bash scripts/p2-mutants.sh; fi
if has gated; then
  { hdr "gated suite (arena build)"
    cd crates
    # everything except the pin test, then each W2 pin seed in its own process (seed 1 stalls until core C1 lands:
    # reported as FAILED, not left out)
    CARGO_BUILD_JOBS=2 $T --test gated -- --test-threads 1 --skip w2_pins_all_agent_league 2>&1 | grep -E "^test |test result|panicked|^[a-z0-9-]+: [0-9]+ beats|W3c|P4|P5|v1.2|^ignored"
    for s in 1 2 3 4; do echo "=== w2_pins_all_agent_league W3_PIN=$s"; W3_PIN=$s $T --test gated -- --test-threads 1 --exact w2_pins_all_agent_league 2>&1 | grep -E "^test |test result|panicked|crank fails|beats \(" | head -8; done
  } 2>&1 | tee "$P2_OUT/gated.txt"
fi
if has cu; then
  { hdr "CU and transaction sizes (arena build; printed by the tests, --nocapture)"
    cd crates
    for t in gated_start_pauses_the_world_at_beat_0 realtime_mode_in_the_arena_build_still_ticks commit_reveal_advance_rules batched_commit_reveal_advance gate_final_only_with_chaos_drop; do
      CARGO_BUILD_JOBS=2 $T --test gated -- --test-threads 1 --nocapture --exact $t 2>&1 | grep -E "CU|tx sizes|^test |test result|panicked"
    done
  } 2>&1 | tee "$P2_OUT/cu.txt"
fi
if has upstream; then
  { hdr "upstream suites, both builds"
    cd crates
    # devnet program dumps the econ / p6 suites load (gitignored; scripts/p4-fixtures.sh), by hash
    ls rush-core-sbf-check/tests/fixtures/mpl_core.so rush-core-sbf-check/tests/fixtures/session_keys.so >/dev/null || { echo "fixtures missing: scripts/p4-fixtures.sh"; exit 1; }
    shasum -a 256 rush-core-sbf-check/tests/fixtures/*.so | sed "s|  .*/|  fixture |"
    for b in off arena; do
      for t in econ p6 harden; do
        echo "=== $t ($b)"
        if [ $b = arena ]; then W3_ARENA=1 CARGO_BUILD_JOBS=2 $T --test $t -- --test-threads 1 2>&1 | grep -E "^test |test result|panicked"; else CARGO_BUILD_JOBS=2 $T --test $t -- --test-threads 1 2>&1 | grep -E "^test |test result|panicked"; fi
      done
    done
  } 2>&1 | tee "$P2_OUT/upstream.txt"
fi
if has host; then
  { hdr "cargo test -p fall_rush (host)"
    cd programs
    echo "=== feature off"; CARGO_BUILD_JOBS=2 cargo test --release -p fall_rush 2>&1 | grep -E "test result|FAILED|panicked"
    echo "=== --features arena"; CARGO_BUILD_JOBS=2 cargo test --release -p fall_rush --features arena 2>&1 | grep -E "test result|FAILED|panicked"
  } 2>&1 | tee "$P2_OUT/host.txt"
fi
if has preview; then
  GW="${W2_GATEWAY:-$ROOT/../fall-rush-arena-w2/services/arena-gateway}"
  { hdr "W2 preview engine replay of every gated dump"; echo "gateway: $GW @ $(git -C "$GW" rev-parse --short HEAD)$(git -C "$GW" diff --quiet || echo +dirty)"
    CR="$ROOT/tools/arena-w3/target/preview-check"; mkdir -p "$CR/src"
    cp tools/arena-w3/preview-check/main.rs "$CR/src/main.rs"; cp "$GW/Cargo.lock" "$CR/Cargo.lock"
    printf "[package]\nname = \"w3-preview-check\"\nversion = \"0.1.0\"\nedition = \"2021\"\npublish = false\n[workspace]\n[dependencies]\narena-gateway = { path = \"%s\" }\n[profile.release]\ndebug = false\n" "$GW" > "$CR/Cargo.toml"
    (cd "$CR" && CARGO_TARGET_DIR="$ROOT/crates/target" CARGO_BUILD_JOBS=2 cargo run --offline --release -q -- "$ROOT/maps" $(ls "$ROOT"/programs/target/w3-preview/*.bin | grep -v "/stall-")) 2>&1 | sed "s|$ROOT/||"
  } 2>&1 | tee "$P2_OUT/preview.txt"
  awk "/preview = chain at the start/ {for(i=1;i<=NF;i++) if(\$i==\"gates;\") {g+=\$(i-1); n++}} END {print \"TOTAL: \" n \" dumps, \" g \" gates (+ the start of each)\"}" "$P2_OUT/preview.txt" | tee -a "$P2_OUT/preview.txt"
fi
if has dumps; then
  mkdir -p "$P2_OUT/dumps"; rm -f "$P2_OUT/dumps/"*.bin.gz
  # gate dumps (W3PV1) only; stall-<tick>.bin are World snapshots for core (C1), kept in docs/proof/a3/stall/
  for f in $(ls programs/target/w3-preview/*.bin | grep -v "/stall-"); do gzip -9 -n -c "$f" > "$P2_OUT/dumps/$(basename $f).gz"; done
  (cd programs/target/w3-preview && shasum -a 256 $(ls *.bin | grep -v "^stall-")) > "$P2_OUT/dumps.sha256"
  echo "dumps: $(ls "$P2_OUT/dumps" | wc -l | tr -d " ") files, $(du -sh "$P2_OUT/dumps" | cut -f1)"
fi
' _ "$ROOT"
