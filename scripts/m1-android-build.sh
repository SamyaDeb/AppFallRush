#!/usr/bin/env bash
# m1-android-build.sh (A11 B6 / MD-10): the development APK, with prechecks.
#   1. disk: free space is printed (no floor: Akash removed the 30 GB rule on 27 Nov; an IL2CPP build can use ~12 GB);
#   2. FFI: librush_core.so must exist and match the current crates (rush-core + rush-core-ffi git trees, recorded by
#      scripts/m0-build-android-ffi.sh in .mobile-stage/ffi-provenance.txt); else it is rebuilt first (under the lock);
#   3. Unity batch build (MobileBuild.AndroidDev, which re-checks the .so and pre-cleans StreamingAssets) under the lock.
#   bash scripts/m1-android-build.sh          → client-unity/Builds/Android/FallRushArena-dev.apk
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
UNITY="${UNITY:-/Applications/Unity/Hub/Editor/6000.3.28f1/Unity.app/Contents/MacOS/Unity}"
echo "[mbuild] disk: $(df -g / | awk 'NR==2 {print $4}') GB free"
SO="$ROOT/client-unity/Assets/Plugins/Android/arm64-v8a/librush_core.so"
WANT="core $(git -C "$ROOT" rev-parse HEAD:crates/rush-core) ffi $(git -C "$ROOT" rev-parse HEAD:crates/rush-core-ffi) dirty 0"
HAVE="$(head -1 "$ROOT/.mobile-stage/ffi-provenance.txt" 2>/dev/null)"
SOSHA="$(shasum -a 256 "$SO" 2>/dev/null | cut -d' ' -f1)"
REC="$(sed -n 's/^so //p' "$ROOT/.mobile-stage/ffi-provenance.txt" 2>/dev/null)"
if [ ! -f "$SO" ] || [ "$HAVE" != "$WANT" ] || [ "$SOSHA" != "$REC" ]; then
  [ -n "$(git -C "$ROOT" status --porcelain -- crates/rush-core crates/rush-core-ffi)" ] && { echo "[mbuild] refused: uncommitted rush-core / FFI changes"; exit 2; }
  echo "[mbuild] librush_core.so missing or stale (have '${HAVE:-none}', want '$WANT'): rebuilding"
  bash "$ROOT/scripts/heavy-lock.sh" m0-android-ffi -- bash "$ROOT/scripts/m0-build-android-ffi.sh" || { echo "[mbuild] FFI build failed"; exit 1; }
  echo "[mbuild] NOTE: the core changed: re-run the ARM64 parity on the phone (scripts/m0-android-device.sh)"
fi
LOG="$ROOT/.mobile-logs/dev-build.log"; mkdir -p "$ROOT/.mobile-logs"
build() { bash "$ROOT/scripts/heavy-lock.sh" m1-android-dev -- "$UNITY" -batchmode -nographics -quit -projectPath "$ROOT/client-unity" \
  -buildTarget Android -executeMethod FallRush.Mobile.Editor.MobileBuild.AndroidDev -logFile "$LOG"; }
build
# NDK r27c clang can segfault transiently on this shared 8 GB Mac (MD-10 note: the crashing file compiles fine alone):
# one retry when the log shows a compiler crash; Bee reuses the objects already built. A real error fails twice.
if ! grep -q "\[mbuild\] result android-dev Succeeded" "$LOG" && grep -q "PLEASE submit a bug report" "$LOG"; then
  cp "$LOG" "$LOG.clang-crash"; echo "[mbuild] clang crashed ($(grep -m1 -o "Running pass '[^']*' on module '[^']*'" "$LOG" | sed 's|.*/||')): retrying once"
  build
fi
grep -E "\[mbuild\] (result|report|FAILED)|error CS" "$LOG" | head -12
APK="$ROOT/client-unity/Builds/Android/FallRushArena-dev.apk"
grep -q "\[mbuild\] result android-dev Succeeded" "$LOG" && [ -f "$APK" ] || { echo "[mbuild] dev build FAILED (log: $LOG)"; exit 1; }
echo "[mbuild] dev APK $(du -h "$APK" | cut -f1) sha256 $(shasum -a 256 "$APK" | cut -d' ' -f1) at $(git -C "$ROOT" rev-parse --short HEAD)$([ -n "$(git -C "$ROOT" status --porcelain -- client-unity scripts tools/mobile-relay)" ] && echo +dirty)"
