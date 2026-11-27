#!/usr/bin/env bash
# m5-android-release.sh: the signed release APK (M5). Sources the keystore env from outside the repo
# (~/.config/fall-rush/android/release.env: FRA_KEYSTORE, FRA_KEYSTORE_PASS, FRA_KEY_ALIAS, FRA_KEY_PASS, mode 600),
# builds under the heavy lock (MobileBuild.AndroidRelease), then verifies the signature and the certificate digest with
# apksigner. Prints no secret. Output: client-unity/Builds/Android/FallRushArena-release.apk
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ENVF="${FRA_RELEASE_ENV:-$HOME/.config/fall-rush/android/release.env}"
UNITY="${UNITY:-/Applications/Unity/Hub/Editor/6000.3.28f1/Unity.app/Contents/MacOS/Unity}"
SDK="${ANDROID_SDK_ROOT:-/Applications/Unity/Hub/Editor/6000.3.28f1/PlaybackEngines/AndroidPlayer/SDK}"
[ -f "$ENVF" ] || { echo "[m5] no $ENVF (the release keystore env)"; exit 1; }
[ "$(stat -f %Lp "$ENVF")" = 600 ] || { echo "[m5] $ENVF must be mode 600"; exit 1; }
set -a; . "$ENVF"; set +a
LOG="$ROOT/.mobile-logs/release-build.log"; mkdir -p "$ROOT/.mobile-logs"
bash "$ROOT/scripts/heavy-lock.sh" m5-android-release -- "$UNITY" -batchmode -nographics -quit -projectPath "$ROOT/client-unity" \
  -buildTarget Android -executeMethod FallRush.Mobile.Editor.MobileBuild.AndroidRelease -logFile "$LOG"
unset FRA_KEYSTORE_PASS FRA_KEY_PASS
grep -E "\[mbuild\] (result|report|FAILED)|error CS" "$LOG" | head -8
APK="$ROOT/client-unity/Builds/Android/FallRushArena-release.apk"
[ -f "$APK" ] || { echo "[m5] no release APK"; exit 1; }
grep -q "FRA_KEYSTORE_PASS\|keystorePass" "$LOG" && grep -n "keystorePass" "$LOG" | head -2  # must be empty
AS="$(ls -d "$SDK"/build-tools/*/apksigner | sort -V | tail -1)"
"$AS" verify --print-certs "$APK" | grep -E "Signer #1 certificate (DN|SHA-256)"
echo "[m5] release APK $(du -h "$APK" | cut -f1) sha256 $(shasum -a 256 "$APK" | cut -d' ' -f1)"
