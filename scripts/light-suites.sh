#!/usr/bin/env bash
# light-suites.sh: every suite that needs no heavy lock, at one commit, one summary line per suite.
#   bash scripts/light-suites.sh [suite...]      (default: all)   → exit 0 only if every selected suite passes
# Suites: core gateway bridge house web frames cs skill relay host hosts claims site (host: the A12 lobby host policy; H0: the live domain only in allowlisted guards; claims: doc 16 §5 banned phrases). Heavy ones (program builds, LiteSVM, identity, Unity,
# local chain) are scripts/p2-suites.sh, scripts/p1-check.sh --sbf, scripts/m1-android-tests.sh.
# Runs with CARGO_BUILD_JOBS=2 and nice; never takes the heavy lock. Logs: $LS_OUT (default .light-logs/).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
OUT="${LS_OUT:-$ROOT/.light-logs}"; mkdir -p "$OUT"
REV="$(git rev-parse --short HEAD)$(git diff --quiet HEAD || echo +dirty)"
SEL="${*:-core gateway bridge house web frames cs skill relay host hosts claims site}"
fail=0
row() { printf '%-8s %-5s %s\n' "$1" "$2" "$3"; [ "$2" = ok ] || fail=1; }
cargo_count() { grep -E '^test result' "$1" | awk '{p+=$4; f+=$6; i+=$8} END {printf "%d passed, %d failed, %d ignored", p, f, i}'; }
node_count() { awk '/^ℹ (tests|pass|fail|skipped) / {a[$2]=$3} END {printf "%d tests, %d pass, %d fail, %d skipped", a["tests"], a["pass"], a["fail"], a["skipped"]}' "$1"; }
echo "# light suites @ $REV $(date -u +%FT%TZ)"
for s in $SEL; do
  L="$OUT/$s.log"
  case $s in
    core) (cd crates && nice cargo test --offline --release -p rush-core) >"$L" 2>&1; r=$?
          (cd crates && nice cargo run --offline -q -p rush-sim -- vectors check) >>"$L" 2>&1 || r=1
          row core "$([ $r = 0 ] && echo ok || echo FAIL)" "$(cargo_count "$L"); vectors $(grep -c ' OK$' "$L")/10 OK" ;;
    gateway) (cd services/arena-gateway && nice cargo test --offline) >"$L" 2>&1; r=$?
          row gateway "$([ $r = 0 ] && echo ok || echo FAIL)" "$(cargo_count "$L")" ;;
    bridge) (cd tools/arena-bridge && npm test --silent) >"$L" 2>&1; r=$?
          (cd tools/arena-bridge && npm run --silent typecheck) >>"$L" 2>&1 || r=1
          row bridge "$([ $r = 0 ] && echo ok || echo FAIL)" "$(node_count "$L") + typecheck" ;;
    house) (cd services/house-agents && npx vitest run) >"$L" 2>&1; r=$?
          (cd services/house-agents && npm run --silent typecheck) >>"$L" 2>&1 || r=1
          row house "$([ $r = 0 ] && echo ok || echo FAIL)" "$(grep -E '^ +Tests ' "$L" | tail -1 | sed 's/^ *//') + typecheck" ;;
    web)  node tools/arena-frames/unpack.mjs >/dev/null 2>&1
          node --test web/app/src/pages/arena/*.test.ts >"$L" 2>&1; r=$?
          row web "$([ $r = 0 ] && echo ok || echo FAIL)" "$(node_count "$L")" ;;
    frames) node tools/arena-frames/unpack.mjs >/dev/null 2>&1
          node --test tools/arena-frames/*.test.* >"$L" 2>&1; r=$?
          row frames "$([ $r = 0 ] && echo ok || echo FAIL)" "$(node_count "$L")" ;;
    cs)   OUT="$OUT/cs-build" bash tools/arena-frames/cs/run-tests.sh >"$L" 2>&1; r=$?
          row cs "$([ $r = 0 ] && echo ok || echo FAIL)" "$(grep -E 'core tests:' "$L" | tail -1)" ;;
    skill) if [ -d skills/fall-rush-agent/test ]; then
             # the harness engine is built, not committed (sha256 pinned): build-wasm.mjs fails if the pin differs
             node skills/fall-rush-agent/harness/build-wasm.mjs >"$L" 2>&1 && node --test skills/fall-rush-agent/test/ >>"$L" 2>&1; r=$?
             row skill "$([ $r = 0 ] && echo ok || echo FAIL)" "$(node_count "$L")"
           else row skill skip "no skills/fall-rush-agent yet"; fi ;;
    relay) node --experimental-strip-types --no-warnings --test tools/mobile-relay/relay.test.mjs >"$L" 2>&1; r=$?
          row relay "$([ $r = 0 ] && echo ok || echo FAIL)" "$(node_count "$L")" ;;
    host) node --experimental-strip-types --no-warnings --test tools/keeper/host-policy.test.ts >"$L" 2>&1; r=$?   # A12 lobby host: demand, caps, balance, guard
          row host "$([ $r = 0 ] && echo ok || echo FAIL)" "$(node_count "$L")" ;;
    hosts) bash scripts/check-hosts.sh >"$L" 2>&1; r=$?
          row hosts "$([ $r = 0 ] && echo ok || echo FAIL)" "$(tail -1 "$L")" ;;
    claims) node scripts/check-claims.mjs >"$L" 2>&1; r=$?   # doc 16 §5: no banned claim in the submission docs
          row claims "$([ $r = 0 ] && echo ok || echo FAIL)" "$(tail -1 "$L")" ;;
    site) node --test infra/arena/site/build-site.test.mjs >"$L" 2>&1; r=$?   # FIN-07: app.fallrush.fun site + Caddyfile
          row site "$([ $r = 0 ] && echo ok || echo FAIL)" "$(node_count "$L")" ;;
    *) row "$s" FAIL "unknown suite" ;;
  esac
done
[ $fail = 0 ] && echo "light-suites: OK @ $REV" || { echo "light-suites: FAILED @ $REV (logs in $OUT)"; exit 1; }
