#!/usr/bin/env bash
# m5-android-size.sh (A11 M5 / B9): the release APK's size before and after the size cuts, on ONE commit: builds the
# signed release twice (scripts/m5-android-release.sh, under the heavy lock), FRA_STRIP=Low (the old setting) then
# FRA_STRIP=Medium (the new default), and writes docs/proof/a11/apk-size.txt with both sizes and the biggest entries.
# FRA_RELEASE_NO_CHAIN=1 when no release chain config exists yet (no devnet Arena deployment).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APK="$ROOT/client-unity/Builds/Android/FallRushArena-release.apk"
OUT="$ROOT/docs/proof/a11/apk-size.txt"
DIRTY=$([ -n "$(git -C "$ROOT" status --porcelain -- client-unity scripts)" ] && echo +dirty)
{ echo "# A11 B9: release APK size at $(git -C "$ROOT" rev-parse --short HEAD)$DIRTY (signed, IL2CPP ARM64)"; } > "$OUT.tmp"
for S in Low Medium; do
  FRA_STRIP=$S bash "$ROOT/scripts/m5-android-release.sh" > "$ROOT/.mobile-logs/size-$S.out" 2>&1 || { echo "[m5size] $S build failed (see .mobile-logs/size-$S.out)"; tail -5 "$ROOT/.mobile-logs/size-$S.out"; exit 1; }
  B=$(stat -f %z "$APK")
  echo "stripping $S: $B bytes ($(du -h "$APK" | cut -f1)) sha256 $(shasum -a 256 "$APK" | cut -d' ' -f1)" >> "$OUT.tmp"
  unzip -lv "$APK" | awk 'NR>3 && $1 ~ /^[0-9]+$/ {print $3, $8}' | sort -rn | head -6 | sed "s/^/  $S compressed: /" >> "$OUT.tmp"
  [ "$S" = Low ] && cp "$APK" "$ROOT/.mobile-logs/release-low.apk"
done
mv "$OUT.tmp" "$OUT"; cat "$OUT"
