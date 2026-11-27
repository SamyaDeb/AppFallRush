#!/usr/bin/env bash
# Runs the gateway's contract suite (services/arena-gateway/tests/bridge_contract.rs, bridge-api v1.2) against this
# bridge over the chain emulator. GW = a gateway checkout at cp/c-gateway >= a9d10f3 (default ~/Downloads/cp-d-gwtest).
# The whole-match test needs the bridge to push events to the test's gateway: ARENA_BRIDGE_CONTRACT_GATEWAY (the test
# listens there) = the bridge's ARENA_GATEWAY_URL. The test build is heavy: run it under scripts/heavy-lock.sh.
# The token is a throwaway test token, not a secret.
set -euo pipefail
GW=${GW:-$HOME/Downloads/cp-d-gwtest}
PORT=${PORT:-8791}
GWPORT=${GWPORT:-8792}
TOKEN=bridge-contract-token-0123456789
HERE=$(cd "$(dirname "$0")/.." && pwd)
DATA=$(mktemp -d)
ARENA_BRIDGE_TOKEN=$TOKEN ARENA_BRIDGE_PORT=$PORT ARENA_BRIDGE_DATA=$DATA QUIET=1 ARENA_GATEWAY_URL=http://127.0.0.1:$GWPORT \
  ARENA_PROGRAM_VERSION=${ARENA_PROGRAM_VERSION:-1.2} node "$HERE/src/main.ts" --emulator &
BR=$!
trap 'kill $BR 2>/dev/null || true; rm -rf "$DATA"' EXIT
for _ in $(seq 50); do curl -sf "localhost:$PORT/healthz" >/dev/null && break; sleep 0.2; done
cd "$GW/services/arena-gateway"
ARENA_BRIDGE_CONTRACT_URL=http://127.0.0.1:$PORT ARENA_BRIDGE_CONTRACT_TOKEN=$TOKEN ARENA_BRIDGE_CONTRACT_GATEWAY=127.0.0.1:$GWPORT \
  CARGO_BUILD_JOBS=2 cargo test --test bridge_contract -- --test-threads=1 "$@"
