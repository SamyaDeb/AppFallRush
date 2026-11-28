#!/usr/bin/env bash
# m2-android-watch.sh (A11 M2): the phone (or emulator) watches a recorded League match on its 2D live board, end to end
# through the real path: W6's fake gateway (tools/arena-frames/serve.mjs, exported read-only from REF) replays a recorded
# frames.md v1 stream on 127.0.0.1:8790, adb reverse maps it to the device, the dev APK opens the board at boot
# (-fallrushArenaWatch) on the pinned local gateway (Mobile/Config/chain-local-arena.json mobile.gateway, devOnly).
# Asserts from logcat: the board connected, frames flowed, beats verified, no exception. Optional --drop-at-s tests
# reconnect + resume.  Plan pass bar (M2): "a recorded match when no gateway is running".
#   bash scripts/m2-android-watch.sh [seconds=90]     Env: SERIAL, REF (default arena-w6), REC (default final-seed2),
#                                                     DROP_AT_S (close the socket once, N s in), SKIP_INSTALL=1
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SECS="${1:-90}"
REF="${REF:-arena-w6}"
REC="${REC:-final-seed2}"
SDK="${ANDROID_SDK_ROOT:-/Applications/Unity/Hub/Editor/6000.3.28f1/PlaybackEngines/AndroidPlayer/SDK}"
A=("$SDK/platform-tools/adb"); [ -n "${SERIAL:-}" ] && A+=(-s "$SERIAL")
PKG=com.fallrusharena.app; ACT=com.fallrusharena.mobile.FallRushActivity
APK="$ROOT/client-unity/Builds/Android/FallRushArena-dev.apk"
LOGS="$ROOT/.mobile-logs"; mkdir -p "$LOGS"
STAGE="$ROOT/.mobile-stage/arena-frames"; mkdir -p "$STAGE"
RUN="m2-watch-$REC-$(date +%Y%m%d-%H%M%S)"
SER="$("${A[@]}" get-serialno 2>/dev/null)"; [ -n "$SER" ] || { echo "[m2watch] no device"; exit 2; }
KIND=phone; [[ "$SER" == emulator-* ]] && KIND=emulator
git -C "$ROOT" show "$REF:tools/arena-frames/serve.mjs" > "$STAGE/serve.mjs" || { echo "[m2watch] no serve.mjs on $REF"; exit 2; }
gunzip -c "$ROOT/tools/mobile-relay/fixtures/arena-$REC.jsonl.gz" > "$STAGE/$REC.jsonl"
lsof -nP -iTCP:8790 -sTCP:LISTEN >/dev/null 2>&1 && { echo "[m2watch] port 8790 is taken (a gateway running?)"; exit 2; }
node "$STAGE/serve.mjs" "$STAGE/$REC.jsonl" --port 8790 ${DROP_AT_S:+--drop-at-s $DROP_AT_S} > "$LOGS/$RUN-serve.log" 2>&1 &
SPID=$!
cleanup() { kill "$SPID" 2>/dev/null; "${A[@]}" reverse --remove tcp:8790 >/dev/null 2>&1; }
trap cleanup EXIT INT TERM
sleep 1
[ "${SKIP_INSTALL:-0}" = 1 ] || "${A[@]}" install -r "$APK" >/dev/null || { echo "[m2watch] install failed"; exit 1; }
"${A[@]}" reverse tcp:8790 tcp:8790 >/dev/null
"${A[@]}" shell am force-stop "$PKG"; "${A[@]}" logcat -c
GLES=""; [ "$KIND" = emulator ] && GLES="-force-gles "
"${A[@]}" shell "am start -n $PKG/$ACT -e unity '$GLES-fallrushArenaWatch'" >/dev/null
sleep "$SECS"
"${A[@]}" exec-out screencap -p > "$LOGS/$RUN.png" 2>/dev/null
"${A[@]}" logcat -d -s Unity:V AndroidRuntime:E > "$LOGS/$RUN-phone.log" 2>&1
"${A[@]}" shell am force-stop "$PKG"
OUT="$LOGS/$RUN.txt"
{
  echo "# A11 M2 watch: recorded '$REC' via $REF serve.mjs on $KIND ($("${A[@]}" shell getprop ro.product.model | tr -d '\r')), ${SECS} s"
  echo "# apk sha256 $(shasum -a 256 "$APK" | cut -d' ' -f1) · repo $(git -C "$ROOT" rev-parse --short HEAD)$([ -n "$(git -C "$ROOT" status --porcelain -- client-unity scripts)" ] && echo +dirty) · ${DROP_AT_S:+drop at ${DROP_AT_S}s}"
  grep -E "\[mwatch\]" "$LOGS/$RUN-phone.log" | sed 's/^.*\[mwatch\]/[mwatch]/' | tail -12
} > "$OUT"
LAST="$(grep -E '\[mwatch\] beat' "$LOGS/$RUN-phone.log" | tail -1)"
VER=$(echo "$LAST" | grep -oE ' verified [0-9]+' | grep -oE '[0-9]+'); VER=${VER:-0} # leading space: never "unverified N"
MSGS=$(echo "$LAST" | grep -oE 'msgs [0-9]+' | grep -oE '[0-9]+'); MSGS=${MSGS:-0}
FAIL=0
grep -q "\[mwatch\] watching world" "$LOGS/$RUN-phone.log" || { echo "FAIL board did not connect" >> "$OUT"; FAIL=1; }
[ "$MSGS" -gt 100 ] || { echo "FAIL only $MSGS messages" >> "$OUT"; FAIL=1; }
[ "$VER" -gt 0 ] || { echo "FAIL no verified beat" >> "$OUT"; FAIL=1; }
grep -qE "FATAL EXCEPTION|NullReferenceException|IndexOutOfRange" "$LOGS/$RUN-phone.log" && { echo "FAIL exception (see $RUN-phone.log)" >> "$OUT"; FAIL=1; }
[ -n "${DROP_AT_S:-}" ] && { G=$(echo "$LAST" | grep -oE 'gen [0-9]+' | grep -oE '[0-9]+'); [ "${G:-1}" -ge 2 ] || { echo "FAIL no reconnect after the drop" >> "$OUT"; FAIL=1; }; }
echo "# result: $([ $FAIL = 0 ] && echo "PASS ($MSGS messages, $VER beats verified)" || echo FAIL) · screenshot $RUN.png" >> "$OUT"
cat "$OUT"
[ $FAIL = 0 ]
