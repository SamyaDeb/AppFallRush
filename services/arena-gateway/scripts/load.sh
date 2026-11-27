#!/usr/bin/env bash
# Load test (W2b): run under the repo's heavy lock, e.g.
#   bash scripts/heavy-lock.sh w2-load -- bash services/arena-gateway/scripts/load.sh 4 10
# Starts the gateway unpaced with throwaway secrets (generated into a temp dir outside the repo, chmod 600, deleted
# afterwards), runs arena-load, prints its JSON report, stops the gateway.
set -euo pipefail
MATCHES="${1:-4}"; SPECT="${2:-10}"
here="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d)"; trap 'kill "${GW:-0}" 2>/dev/null || true; rm -rf "$tmp"' EXIT
umask 077
export ARENA_SALT_KEY="$(openssl rand -hex 32)" ARENA_SERVICE_TOKEN="$(openssl rand -hex 24)"
export ARENA_BIND=127.0.0.1:18790 ARENA_MAPS_DIR="$here/../../maps" ARENA_STATE_DIR="$tmp/state" ARENA_PACE=0 ARENA_BEAT_DEADLINE_MS=1000
cd "$here"
cargo build --release --features load --bins -q
./target/release/arena-gateway >"$tmp/gw.out" 2>"$tmp/gw.err" &
GW=$!
for _ in $(seq 50); do curl -fs http://127.0.0.1:18790/healthz >/dev/null && break; sleep 0.1; done
./target/release/arena-load --url 127.0.0.1:18790 --pid "$GW" --matches "$MATCHES" --spectators "$SPECT" --maps "$here/../../maps"
echo "gateway log lines: $(wc -l <"$tmp/gw.out")  alerts: $(grep -c '"alert"' "$tmp/gw.err" || true)"
