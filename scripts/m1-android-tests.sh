#!/usr/bin/env bash
# m1-android-tests.sh: the mobile EditMode tests (FallRush.Tests.Mobile: live guard, Solana layer, phone tx bytes vs
# packages/chain, quality tiers) + the relay's node tests. Unity runs under the heavy lock.
#   bash scripts/m1-android-tests.sh        → prints "[mtests] unity P/T passed, node ok"; exit 0 only if all pass
#   runs on the Android target by default, so the shared code's #if UNITY_ANDROID blocks compile and their tests run;
#   TARGET= (empty) keeps the editor's own target: the Android-only tests are then inconclusive and the run FAILS
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
UNITY="${UNITY:-/Applications/Unity/Hub/Editor/6000.3.28f1/Unity.app/Contents/MacOS/Unity}"
TARGET="${TARGET-Android}" # the shared code's #if UNITY_ANDROID blocks compile only on the Android target (TARGET= for the editor default)
OUT="$ROOT/.mobile-logs"; mkdir -p "$OUT"
XML="$OUT/mobile-editmode.xml"; LOG="$OUT/mobile-editmode.log"
rm -f "$XML"
cd "$ROOT"
node --experimental-strip-types --no-warnings --test tools/mobile-relay/relay.test.mjs > "$OUT/relay-tests.log" 2>&1
NODE=$?
bash "$ROOT/scripts/heavy-lock.sh" m1-mobile-tests -- "$UNITY" -batchmode -nographics -projectPath "$ROOT/client-unity" \
  ${TARGET:+-buildTarget "$TARGET"} -runTests -testPlatform EditMode -assemblyNames FallRush.Tests.Mobile -testResults "$XML" -logFile "$LOG"
[ -f "$XML" ] || { grep -E "error CS|Exception" "$LOG" | head -20; echo "[mtests] no results (compile error?)"; exit 1; }
TOTAL=$(grep -o 'total="[0-9]*"' "$XML" | head -1 | grep -o '[0-9]*')
PASSED=$(grep -o 'passed="[0-9]*"' "$XML" | head -1 | grep -o '[0-9]*')
grep -o '<test-case [^>]*result="Failed"[^>]*' "$XML" | grep -o 'fullname="[^"]*"' | head -20
grep -o '\[phone-tx\][^<]*\|\[solana-tx\][^<]*' "$XML" | head -4
INC=$(grep -o 'inconclusive="[0-9]*"' "$XML" | head -1 | grep -o '[0-9]*')
echo "[mtests] unity $PASSED/$TOTAL passed (${INC:-0} inconclusive, target ${TARGET:-editor default}), node $([ $NODE = 0 ] && echo ok || echo FAILED)"
[ "$PASSED" = "$TOTAL" ] && [ $NODE = 0 ]
