#!/usr/bin/env bash
# A6 devnet: byte-exact offline replay of every match in the given run dirs (tools/arena-bridge/r5/replay-check/main.rs,
# built against this tree's gateway crate; the gates dumps are gunzipped to a temp dir). Prints one line per match.
#   bash scripts/a6-replay-check.sh docs/proof/a6/devnet/<run>...
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GW="$ROOT/services/arena-gateway"
CR="$GW/target/a6-replay-check"; mkdir -p "$CR/src"
cp "$ROOT/tools/arena-bridge/r5/replay-check/main.rs" "$CR/src/main.rs"; cp "$GW/Cargo.lock" "$CR/Cargo.lock"
printf '[package]\nname = "a6-replay-check"\nversion = "0.1.0"\nedition = "2021"\npublish = false\n[workspace]\n[dependencies]\narena-gateway = { path = "%s" }\nserde_json = "1"\nhex = "0.4"\n[profile.release]\ndebug = false\n' "$GW" > "$CR/Cargo.toml"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
ARGS=()
for d in "$@"; do
  for r in "$d"/m*-replay.json; do
    m="$(basename "$r" -replay.json)"
    gunzip -c "$d/$m-gates.bin.gz" > "$TMP/$(basename "$d")-$m-gates.bin"
    ARGS+=("${r#$ROOT/}" "$TMP/$(basename "$d")-$m-gates.bin")
  done
done
cd "$ROOT"
(cd "$CR" && CARGO_BUILD_JOBS=2 cargo build --offline --release -q) >&2
"${CARGO_TARGET_DIR:-$CR/target}/release/a6-replay-check" "$ROOT/maps" "${ARGS[@]}"
