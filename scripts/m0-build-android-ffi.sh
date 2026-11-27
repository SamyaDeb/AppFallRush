#!/usr/bin/env bash
# m0-build-android-ffi.sh — rush-core-ffi for Android arm64-v8a → client-unity/Assets/Plugins/Android/arm64-v8a/librush_core.so
# (the name the client's DllImport("rush_core") loads on Android). Same crate, same release profile (lto fat, panic abort,
# codegen-units 1) as the Mac bundle (scripts/p1-build-ffi.sh); only the target differs. rush-core is integer-only, so the
# phone must give the same digests as native / WASM / sBPF (checked on the device by the Mobile self-test, M0).
#
#   bash scripts/m0-build-android-ffi.sh            # build + install + print sha256
# Env: ANDROID_NDK_HOME (default: Unity 6000.3.28f1's NDK), ANDROID_API (default 26), CARGO_BUILD_JOBS (default 2).
# Heavy job: wrap with scripts/heavy-lock.sh when other sessions are building.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
UNITY_ANDROID="/Applications/Unity/Hub/Editor/6000.3.28f1/PlaybackEngines/AndroidPlayer"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$UNITY_ANDROID/NDK}"
API="${ANDROID_API:-26}"
[ -d "$ANDROID_NDK_HOME" ] || { echo "NDK not found at $ANDROID_NDK_HOME (install Unity Android Build Support)" >&2; exit 1; }
command -v cargo-ndk >/dev/null || { echo "cargo-ndk missing: cargo install cargo-ndk --locked" >&2; exit 1; }
rustup target list --installed | grep -qx aarch64-linux-android || { echo "rustup target add aarch64-linux-android" >&2; exit 1; }

cd "$ROOT/crates"
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" nice -n 10 cargo ndk -t arm64-v8a -P "$API" build --locked --offline --release -p rush-core-ffi
SO=target/aarch64-linux-android/release/librush_core_ffi.so
DEST="$ROOT/client-unity/Assets/Plugins/Android/arm64-v8a"
mkdir -p "$DEST"
cp "$SO" "$DEST/librush_core.so"
"$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/darwin-x86_64/bin/llvm-strip" --strip-unneeded "$DEST/librush_core.so"
file "$DEST/librush_core.so"
"$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/darwin-x86_64/bin/llvm-nm" -D --defined-only "$DEST/librush_core.so" | grep -c ' T rc' | xargs echo "exported rc* symbols:"
shasum -a 256 "$SO" "$DEST/librush_core.so"
# B6: provenance = the git trees of the crates the .so is built from (+ dirty flag); scripts/m1-android-build.sh rebuilds
# when it no longer matches HEAD (and the parity must be re-run on the phone after any core / FFI change)
mkdir -p "$ROOT/.mobile-stage"
{ echo "core $(git -C "$ROOT" rev-parse HEAD:crates/rush-core) ffi $(git -C "$ROOT" rev-parse HEAD:crates/rush-core-ffi) dirty $(git -C "$ROOT" status --porcelain -- crates/rush-core crates/rush-core-ffi | wc -l | tr -d ' ')";
  echo "so $(shasum -a 256 "$DEST/librush_core.so" | cut -d' ' -f1)"; } > "$ROOT/.mobile-stage/ffi-provenance.txt"
cat "$ROOT/.mobile-stage/ffi-provenance.txt"
