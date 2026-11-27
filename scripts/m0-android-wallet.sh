#!/usr/bin/env bash
# m0-android-wallet.sh: the M0 wallet kill test (MD-01) on a device with an MWA wallet (fakewallet on the emulator).
# Launches the dev APK with -m0wallet (Mobile/Core/MobileWalletTest.cs: authorize → signMessage → reauthorize →
# signTransaction of the phone's own create_session_v2, all verified on the phone, nothing sent) and, for
# fakewallet only, taps its approve buttons through uiautomator (never decline / "simulate" buttons). On a phone with a
# real wallet, approve by hand (AUTO_TAP=0). Writes docs/proof/a11/wallet-kill-test.txt; exit 0 only on PASS 4/4.
#   bash scripts/m0-android-wallet.sh      Env: SERIAL · AUTO_TAP (default 1 when fakewallet is installed)
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SDK="${ANDROID_SDK_ROOT:-/Applications/Unity/Hub/Editor/6000.3.28f1/PlaybackEngines/AndroidPlayer/SDK}"
A=("$SDK/platform-tools/adb"); [ -n "${SERIAL:-}" ] && A+=(-s "$SERIAL")
PKG=com.fallrusharena.app; ACT=com.fallrusharena.mobile.FallRushActivity; FW=com.solana.mobilewalletadapter.fakewallet
OUT="$ROOT/docs/proof/a11/wallet-kill-test.txt"
FAKE=0; "${A[@]}" shell pm list packages | grep -q "$FW" && FAKE=1
AUTO_TAP="${AUTO_TAP:-$FAKE}"
UARGS="-m0wallet"; "${A[@]}" get-serialno | grep -q '^emulator-' && UARGS="-force-gles -m0wallet"
"${A[@]}" shell am force-stop "$PKG"; "${A[@]}" logcat -c
"${A[@]}" shell "am start -n $PKG/$ACT -e unity '$UARGS'" >/dev/null
LOG="$(mktemp)"; TAPS=0
for _ in $(seq 1 120); do
  sleep 2
  "${A[@]}" logcat -d -s Unity:I > "$LOG" 2>/dev/null
  grep -qE '\[m0wallet\] (PASS|FAIL)' "$LOG" && break
  [ "$AUTO_TAP" = 1 ] || continue
  "${A[@]}" shell uiautomator dump /sdcard/fra-ui.xml >/dev/null 2>&1
  XML="$("${A[@]}" shell cat /sdcard/fra-ui.xml 2>/dev/null)"
  echo "$XML" | grep -q "package=\"$FW\"" || continue
  # first enabled clickable button whose text is an approval (fakewallet: AUTHORIZE / SIGN / APPROVE / OK …)
  B="$(echo "$XML" | grep -oE '<node [^>]*>' | grep 'clickable="true"' | grep 'enabled="true"' \
       | grep -E 'text="(AUTHORIZE|Authorize|APPROVE|Approve|SIGN|Sign|OK|Ok|ACCEPT|Accept|CONTINUE|Continue)"' | head -1)"
  [ -n "$B" ] || continue
  read -r x1 y1 x2 y2 < <(echo "$B" | grep -oE 'bounds="\[[0-9]+,[0-9]+\]\[[0-9]+,[0-9]+\]"' | grep -oE '[0-9]+' | tr '\n' ' ')
  T="$(echo "$B" | grep -oE 'text="[^"]*"')"
  "${A[@]}" shell input tap $(((x1 + x2) / 2)) $(((y1 + y2) / 2)); TAPS=$((TAPS + 1))
  echo "[m0wallet-driver] tapped $T"
done
mkdir -p "$(dirname "$OUT")"
{
  echo "# A11 M0 wallet kill test (MD-01: Java MWA clientlib 2.1.1 bridge), $(date -u +%FT%TZ)"
  echo "# device: $("${A[@]}" shell getprop ro.product.model | tr -d '\r'), Android $("${A[@]}" shell getprop ro.build.version.release | tr -d '\r'); wallet app: $([ $FAKE = 1 ] && echo "fakewallet (solana-mobile/mobile-wallet-adapter v2.2.1 fakewallet-v1-release.apk, sha256 ba0b09ef…a088af)" || echo "installed wallet")"
  echo "# approvals: $([ "$AUTO_TAP" = 1 ] && echo "tapped by uiautomator ($TAPS taps, approve buttons only)" || echo "by hand")"
  echo "# nothing is sent to any cluster: the signed create_session_v2 is verified on the phone and dropped"
  grep -oE '\[m0wallet\].*' "$LOG"
} > "$OUT"
cat "$OUT"; rm -f "$LOG"
grep -qE '\[m0wallet\] PASS 4/4' "$OUT"
