#!/usr/bin/env bash
# m1-android-check.sh (A11 B7 / S1 / S2): adb-driven checks of an installed APK on the phone (or emulator), with
# logcat assertions. Run after every build. Prints one PASS / FAIL line per check and exits non-zero on any FAIL.
#   bash scripts/m1-android-check.sh dev       the development APK: boot, hostile links, ARM64 parity 10/10
#   bash scripts/m1-android-check.sh release   the release APK: boot, hostile links, and every debug trigger inert (S2)
# Env: SERIAL (adb device), APK (default: the build for the mode), SKIP_INSTALL=1, LOGS (default .mobile-logs)
# The device and the APK are written into the log header; numbers are tagged "phone" or "emulator" from the serial.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MODE="${1:-dev}"
SDK="${ANDROID_SDK_ROOT:-/Applications/Unity/Hub/Editor/6000.3.28f1/PlaybackEngines/AndroidPlayer/SDK}"
A=("$SDK/platform-tools/adb"); [ -n "${SERIAL:-}" ] && A+=(-s "$SERIAL")
PKG=com.fallrusharena.app
ACT=com.fallrusharena.mobile.FallRushActivity
case "$MODE" in
  dev) APK="${APK:-$ROOT/client-unity/Builds/Android/FallRushArena-dev.apk}" ;;
  release) APK="${APK:-$ROOT/client-unity/Builds/Android/FallRushArena-release.apk}" ;;
  *) echo "usage: m1-android-check.sh dev|release"; exit 2 ;;
esac
LOGS="${LOGS:-$ROOT/.mobile-logs}"; mkdir -p "$LOGS"
OUT="$LOGS/check-$MODE-$(date +%Y%m%d-%H%M%S).txt"
SER="$("${A[@]}" get-serialno 2>/dev/null)"; [ -n "$SER" ] || { echo "[mcheck] no device"; exit 2; }
KIND=phone; [[ "$SER" == emulator-* ]] && KIND=emulator
FAILS=0
say() { echo "$*" | tee -a "$OUT"; }
pass() { say "PASS $1"; }
fail() { say "FAIL $1"; FAILS=$((FAILS + 1)); }
{
  echo "# A11 device check: $MODE on $KIND ($("${A[@]}" shell getprop ro.product.model | tr -d '\r'), Android $("${A[@]}" shell getprop ro.build.version.release | tr -d '\r'))"
  echo "# apk $(basename "$APK") sha256 $(shasum -a 256 "$APK" | cut -d' ' -f1) · repo $(git -C "$ROOT" rev-parse --short HEAD)$([ -n "$(git -C "$ROOT" status --porcelain -- client-unity scripts)" ] && echo +dirty)"
} | tee "$OUT"
[ "${SKIP_INSTALL:-0}" = 1 ] || "${A[@]}" install -r "$APK" >/dev/null || { fail "install"; exit 1; }
GLES=""; [ "$KIND" = emulator ] && GLES="-force-gles " # MD-11

# start the app with an optional data URI / unity extra, wait, capture Unity logcat
run() { # $1 label, $2 data uri ('' = none), $3 unity extra ('' = none), $4 seconds
  "${A[@]}" shell am force-stop "$PKG"; "${A[@]}" logcat -c
  local cmd="am start -W -n $PKG/$ACT"
  [ -n "$2" ] && cmd="$cmd -a android.intent.action.VIEW -d '$2'"
  [ -n "$3" ] && cmd="$cmd -e unity '$GLES$3'"
  [ -z "$3" ] && [ -n "$GLES" ] && cmd="$cmd -e unity '$GLES'"
  "${A[@]}" shell "$cmd" >/dev/null 2>&1
  sleep "$4"
  "${A[@]}" logcat -d -s Unity:V AndroidRuntime:E > "$LOGS/check-$1.log" 2>&1
}
alive() { "${A[@]}" shell pidof "$PKG" >/dev/null 2>&1; }

# 1. boot: the menu comes up, no managed exception, process alive
run boot "" "" 20
# the first launch after an install on a cold emulator can take > 20 s to reach the menu: poll up to 45 s in all
for _ in $(seq 1 25); do
  grep -q "\[mlink\] classic rooms hidden" "$LOGS/check-boot.log" && break
  sleep 1; "${A[@]}" logcat -d -s Unity:V AndroidRuntime:E > "$LOGS/check-boot.log" 2>&1
done
if alive && ! grep -q "FATAL EXCEPTION\|NullReferenceException" "$LOGS/check-boot.log"; then pass "boot ($KIND)"; else fail "boot ($KIND): see $LOGS/check-boot.log"; fi
grep -q "\[mlink\] classic rooms hidden (2 mode cards)" "$LOGS/check-boot.log" && pass "classic CREATE / JOIN hidden (on-chain only)" || fail "classic CREATE / JOIN still shown"

# 2. hostile links (S1): none may carry a relay / chain / server parameter into the app
i=0
for L in "fallrusharena://watch?onchain=local&onchainurl=ws://203.0.113.9:8788/" \
         "fallrusharena://watch#onchainurl=ws://203.0.113.9/" \
         "fallrusharena://duel/abc?server=wss://203.0.113.9" \
         "fallrusharena://watch?dev=1&autobet=5&quickplay=1" \
         "fallrusharena://user@watch:1/x"; do
  i=$((i + 1)); run "link$i" "$L" "" 12
  if grep -q "203.0.113.9" "$LOGS/check-link$i.log"; then fail "hostile link $i reached the app: $L"
  elif grep -q "\[mlink\] link → Watch" "$LOGS/check-link$i.log"; then fail "hostile link $i was accepted as Watch: $L"
  else pass "hostile link $i ignored"; fi
done
run linkok "fallrusharena://watch" "" 15
grep -q "\[mlink\] link → Watch" "$LOGS/check-linkok.log" && pass "clean watch link routed" || fail "clean watch link not routed"

if [ "$MODE" = release ]; then
  # 3. S2: every debug trigger is inert in release (compiled out + FallRushActivity drops the extra)
  for T in -m0parity -m0wallet -m5notify -fallrushQuickPlay -fallrushArenaWatch -fallrushCrowdTest "-fallrushRelayKeys -fallrushOnchain local" "-fallrushOnchainUrl ws://203.0.113.9:8788/"; do
    n=$(echo "$T" | tr -c 'a-zA-Z0-9' '_'); run "trig$n" "" "$T" 12
    if grep -qE "\[m0parity\]|\[m0wallet\]|\[mplay\] quick play|\[mwatch\] auto watch|\[mcrowd\] test|203\.0\.113\.9|notify" "$LOGS/check-trig$n.log"; then fail "release reacted to '$T'"; else pass "release ignores '$T'"; fi
  done
  "${A[@]}" shell dumpsys package "$PKG" | grep -q "flags=.*DEBUGGABLE" && fail "release APK is debuggable" || pass "release APK not debuggable"
  "${A[@]}" shell dumpsys package "$PKG" | grep -q "ALLOW_BACKUP" && fail "allowBackup is on" || pass "allowBackup off"
else
  # 3. dev: ARM64 parity 10/10 (Mobile/Core/MobileParityTest.cs)
  run parity "" "-m0parity" 60
  grep -qE "\[m0parity\] PASS 10/10" "$LOGS/check-parity.log" && pass "ARM64 parity 10/10 ($KIND): $(grep -oE '\[m0parity\] PASS 10/10.*' "$LOGS/check-parity.log")" || fail "ARM64 parity ($KIND): $(grep -oE '\[m0parity\] (PASS|FAIL).*' "$LOGS/check-parity.log" | tail -1)"
fi
"${A[@]}" shell am force-stop "$PKG"
say "# result: $([ $FAILS = 0 ] && echo PASS || echo "FAIL ($FAILS)") · log $OUT"
[ $FAILS = 0 ]
