#!/usr/bin/env bash
# m0-android-device.sh — M0 on a device: install the dev APK, run the rush-core ARM64 parity test (all 10 vector files),
# write docs/proof/a11/arm64-parity.txt. Uses a connected phone if there is one, else boots the "fra34" emulator
# (Android 14 ARM64, Apple Silicon = native ARM64 execution). Run it under scripts/heavy-lock.sh.
#
#   bash scripts/heavy-lock.sh m0-device -- bash scripts/m0-android-device.sh [parity|boot|install]
#     boot     start the emulator (window shown, so a Play Store sign-in can be done by hand) and wait for boot
#     install  boot + install the APK
#     parity   boot + install + the parity run + the proof file (default)
# Env: APK (default client-unity/Builds/Android/FallRushArena-dev.apk) · AVD (default fra34) · SERIAL (pick a device)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SDK="${ANDROID_SDK_ROOT:-/Applications/Unity/Hub/Editor/6000.3.28f1/PlaybackEngines/AndroidPlayer/SDK}"
ADB="$SDK/platform-tools/adb"
EMU="$SDK/emulator/emulator"
APK="${APK:-$ROOT/client-unity/Builds/Android/FallRushArena-dev.apk}"
AVD="${AVD:-fra34}"
PKG=com.fallrusharena.app
ACT=com.fallrusharena.mobile.FallRushActivity
OUT="$ROOT/docs/proof/a11/arm64-parity.txt"
MODE="${1:-parity}"

pick_device() {
  [ -n "${SERIAL:-}" ] && { echo "$SERIAL"; return; }
  "$ADB" devices | awk 'NR>1 && $2=="device" {print $1}' | grep -v '^emulator-' | head -1 || true
}

boot_emulator() {
  local s
  s="$("$ADB" devices | awk 'NR>1 && $2=="device" && /^emulator-/ {print $1}' | head -1 || true)"
  if [ -z "$s" ]; then
    echo "[m0dev] booting emulator $AVD …" >&2
    nohup "$EMU" -avd "$AVD" -no-snapshot-save -no-boot-anim -gpu host -feature -Vulkan -netdelay none -netspeed full \
      > "${TMPDIR:-/tmp}/fra-emulator.log" 2>&1 &
    for _ in $(seq 1 90); do
      sleep 4
      s="$("$ADB" devices | awk 'NR>1 && $2=="device" && /^emulator-/ {print $1}' | head -1 || true)"
      [ -n "$s" ] && break
    done
    [ -n "$s" ] || { echo "[m0dev] emulator did not come up (see ${TMPDIR:-/tmp}/fra-emulator.log)" >&2; exit 1; }
  fi
  for _ in $(seq 1 90); do
    [ "$("$ADB" -s "$s" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ] && { echo "$s"; return; }
    sleep 4
  done
  echo "[m0dev] boot not completed on $s" >&2; exit 1
}

DEV="$(pick_device)"
[ -n "$DEV" ] || DEV="$(boot_emulator)"
A=("$ADB" -s "$DEV")
echo "[m0dev] device $DEV: $("${A[@]}" shell getprop ro.product.model | tr -d '\r') Android $("${A[@]}" shell getprop ro.build.version.release | tr -d '\r') abi $("${A[@]}" shell getprop ro.product.cpu.abi | tr -d '\r')"
[ "$MODE" = boot ] && exit 0

[ -f "$APK" ] || { echo "[m0dev] no APK at $APK (build: MobileBuild.AndroidDev)"; exit 1; }
echo "[m0dev] install $(du -h "$APK" | cut -f1) $APK"
# a different signing key (release ↔ dev) cannot update in place: uninstall first (the app's data goes with it)
if ! OUTI="$("${A[@]}" install -r -g "$APK" 2>&1)"; then
  echo "$OUTI" | grep -q INSTALL_FAILED_UPDATE_INCOMPATIBLE || { echo "$OUTI" >&2; exit 1; }
  echo "[m0dev] signing key changed: uninstall + install"
  "${A[@]}" uninstall "$PKG" >/dev/null
  "${A[@]}" install -g "$APK" >/dev/null
fi
[ "$MODE" = install ] && exit 0

"${A[@]}" shell am force-stop "$PKG" || true
"${A[@]}" logcat -c
# The emulator's Vulkan path (gfxstream on Apple Silicon) spins the gfx thread at 100 % sys before the first scene;
# GLES 3 there (MD-11). Phones keep Vulkan. The extra is one remote-shell string, so it is quoted twice.
UARGS="-m0parity"; [[ "$DEV" == emulator-* ]] && UARGS="-force-gles -m0parity"
"${A[@]}" shell "am start -n $PKG/$ACT -e unity '$UARGS'" >/dev/null
LOG="$(mktemp)"
for _ in $(seq 1 150); do
  sleep 2
  "${A[@]}" logcat -d -s Unity:I > "$LOG" 2>/dev/null || true
  grep -qE '\[m0parity\] (PASS|FAIL) [0-9]+/' "$LOG" && break
done

KIND=phone; [[ "$DEV" == emulator-* ]] && KIND=emulator
mkdir -p "$(dirname "$OUT")"
{
  echo "# A11 M0: rush-core ARM64 parity on Android ($(date -u +%FT%TZ))"
  echo "# device: $("${A[@]}" shell getprop ro.product.manufacturer | tr -d '\r') $("${A[@]}" shell getprop ro.product.model | tr -d '\r'), Android $("${A[@]}" shell getprop ro.build.version.release | tr -d '\r') (API $("${A[@]}" shell getprop ro.build.version.sdk | tr -d '\r')), abi $("${A[@]}" shell getprop ro.product.cpu.abi | tr -d '\r'), serial kind $KIND"
  echo "# apk sha256 $(shasum -a 256 "$APK" | cut -d' ' -f1)"
  echo "# librush_core.so sha256 $(shasum -a 256 "$ROOT/client-unity/Assets/Plugins/Android/arm64-v8a/librush_core.so" | cut -d' ' -f1)"
  echo "# launch args: $UARGS"
  echo "# vectors: crates/rush-core/tests/vectors/*.bin, every case run (rc_vectors over the full count), digest vs the header"
  grep -oE '\[m0parity\].*' "$LOG"
} > "$OUT"
cat "$OUT"
rm -f "$LOG"
grep -qE '\[m0parity\] PASS 10/10' "$OUT"
