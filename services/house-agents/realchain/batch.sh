#!/usr/bin/env bash
# One W5 real-chain batch, run by w5-local.sh under scripts/heavy-lock.sh. Kept in its own file (not `bash -c '<text>'`):
# heavy-lock's blocker check matches process command lines, and a waiter whose argv carried this text (it names the
# stack binaries) counted as a blocker and deadlocked the queue for every session (found by W6, 2026-11-28).
# args: HA R5 SO GWB CFG STATE HENV GWP BRP RUN PAR
set -uo pipefail
HA="$1"; R5="$2"; SO="$3"; GWB="$4"; CFG="$5"; STATE="$6"; HENV="$7"; GWP="$8"; BRP="$9"; RUN="${10}"; PAR="${11}"
LOGS="$RUN"; KP="$HOME/.config/fall-rush/arena/fall_rush_arena-keypair.json"
STACK_RE="(^|/)(mb-stack|mb-test-validator|solana-test-validator|ephemeral-validator|query-filtering-service|vrf-oracle)( |$)"
# a previous batch may still be shutting its validators down: give it 60 s before refusing
for i in $(seq 1 60); do pgrep -f "$STACK_RE" >/dev/null || break; sleep 1; done
if pgrep -fl "$STACK_RE" >/dev/null; then echo "a validator is already running (another session?):"; pgrep -fl "$STACK_RE" | cut -c1-120; exit 1; fi
PIDS=""; MP=""
cleanup() {
  local code=$?; trap - EXIT INT TERM
  for p in ${MP:-}; do kill -TERM "$p" 2>/dev/null; done   # only the matches of this batch (a waiting batch carries the same text)
  for p in $PIDS; do kill -TERM "$p" 2>/dev/null; done; sleep 2; for p in $PIDS; do kill -9 "$p" 2>/dev/null; done
  pkill -f "$STACK_RE" 2>/dev/null
  echo "stack stopped $(date +%T)"; exit "$code"
}
trap cleanup EXIT INT TERM
WORK="$STATE/stack"; rm -rf "$WORK" "$STATE/bridge-data" "$STATE/gw-state" "$STATE/setup.json"; mkdir -p "$WORK"; cd "$WORK"
WALLET=$(solana-keygen pubkey "$HOME/.config/solana/id.json")
T0=$(date +%s)
# the stack clones 3 read-only programs from devnet at start: a transient devnet RPC error kills it, so retry (3 tries)
for attempt in 1 2 3; do
  RUST_LOG=info mb-stack --reset \
    --account mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev "$R5/programs/tests/fixtures/local-validator-identity-account.json" \
    --upgradeable-program "$KP" "$SO" "$WALLET" \
    --url https://api.devnet.solana.com --clone-upgradeable-program KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5 \
    --clone-upgradeable-program CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d \
    --clone-upgradeable-program ComtrB2KEaWgXsW1dhr1xYL4Ht4Bjj3gXnnL6KMdABq \
    > "$LOGS/mb-stack.log" 2>&1 < /dev/null &
  PIDS="$!"
  for i in $(seq 1 240); do grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" && break; sleep 1; done
  grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" && break
  echo "stack attempt $attempt failed: $(grep -m1 -E "Error|exited" "$LOGS/mb-stack.log" | cut -c1-160)"
  for p in $PIDS; do kill -TERM "$p" 2>/dev/null; done; PIDS=""; pkill -f "$STACK_RE" 2>/dev/null; sleep 10
done
grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" || { echo "mb-stack not ready after 3 tries"; tail -30 "$LOGS/mb-stack.log"; exit 1; }
VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:8899 WEBSOCKET_URL=ws://localhost:8900 RUST_LOG=info vrf-oracle > "$LOGS/vrf-base.log" 2>&1 < /dev/null &
PIDS="$PIDS $!"
VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:7799 WEBSOCKET_URL=ws://localhost:7800 RUST_LOG=info vrf-oracle > "$LOGS/vrf-er.log" 2>&1 < /dev/null &
PIDS="$PIDS $!"
sleep 3
solana airdrop 100 "$WALLET" --url http://localhost:8899 >/dev/null 2>&1 || true
# R-9 root cause: the bridge's post-match drop-queue top-up goes through the MagicBlock ephemeral SPL token program,
# which draws on its global "rent" lamport pool (PDA ["rent"] of SPLxh1LV…, a system account holding ~13 SOL on
# devnet). A fresh local chain has no such account, so every top-up failed (Custom 1), the next match's
# open_markets waited on it and its create timed out: a stack served only 2 matches. Fund the pool as devnet has it.
solana airdrop 20 4RvdEGaUyChj3AketeBZoY1EotNtPveMFUXL8DVetrAp --url http://localhost:8899 >/dev/null 2>&1 || echo "rent pool airdrop failed"
echo "stack up in $(( $(date +%s) - T0 ))s"
cd "$R5"
PAYERS="$(solana-keygen pubkey "$CFG/crank-payer.json")"
R5_STATE="$STATE" R5_PAYERS="$PAYERS" node --no-warnings "$R5/tools/arena-bridge/r5/setup.ts" > "$RUN/setup.json" 2> "$RUN/setup.err" || { echo "set-up failed"; tail -20 "$RUN/setup.err"; exit 1; }
cp "$RUN/setup.json" "$STATE/setup.json"
echo "set-up done $(date +%T)"
# the bridge (R5 W3c shim over the unchanged W4 bridge) and the gateway on the chain
( cd "$R5" && R5_STATE="$STATE" ARENA_BRIDGE_ENV_FILE="$CFG/bridge.env" ARENA_IDS=5,6 ARENA_PROGRAM_VERSION=1.2 ARENA_BRIDGE_DATA="$STATE/bridge-data" \
  ARENA_BRIDGE_PORT=$BRP ARENA_GATEWAY_URL=http://127.0.0.1:$GWP ARENA_NET=local \
  exec node --no-warnings "$R5/tools/arena-bridge/r5/bridge-shim.ts" > "$RUN/bridge.log" 2>&1 ) &
PIDS="$PIDS $!"
( set -a; . "$CFG/gateway.env"; set +a; cd "$R5" && ARENA_CHAIN=bridge ARENA_LOCAL_STACK=1 ARENA_BRIDGE_URL=http://127.0.0.1:$BRP ARENA_ER_RPC_URL=http://127.0.0.1:7799 \
  ARENA_MAPS_DIR="$R5/maps" ARENA_STATE_DIR="$STATE/gw-state" ARENA_BIND=127.0.0.1:$GWP ARENA_PUBLIC_URL=http://127.0.0.1:$GWP ARENA_PACE=1 \
  ARENA_SEAT_FILL=house exec "$GWB" > "$RUN/gateway.log" 2>&1 ) &
PIDS="$PIDS $!"
for i in $(seq 1 60); do curl -sf http://127.0.0.1:$BRP/healthz >/dev/null && curl -sf http://127.0.0.1:$GWP/healthz >/dev/null && break; sleep 1; done
curl -s http://127.0.0.1:$GWP/healthz; echo
# the house agents (real LLM; the persona tiers as configured) play every seat
cd "$HA"
export ARENA_GATEWAY_URL=http://127.0.0.1:$GWP HOUSE_DAILY_USD_CAP="${HOUSE_DAILY_USD_CAP:-15}" HOUSE_MAX_LLM_CALLS=0 HOUSE_MAX_MATCHES_PER_HOUR=0 \
  HOUSE_DAILY_TOKEN_BUDGET=0 HOUSE_LOG=json HOUSE_STATE_DIR=runs HOUSE_FALLBACK=auto
n=0
running() { local c=0; for p in $MP; do kill -0 "$p" 2>/dev/null && c=$((c+1)); done; echo $c; }
while IFS= read -r args; do
  [ -z "$args" ] && continue
  n=$((n+1))
  # count only the match processes (the bridge and the gateway are background jobs of this shell too)
  while [ "$(running)" -ge "$PAR" ]; do sleep 2; done
  ( node_modules/.bin/tsx src/main.ts match --env "$CFG/gateway.env,$HENV" --rounds full $args --out "$RUN/m$n.json" > /dev/null 2> "$RUN/m$n.log"; echo "m$n done $(date +%T) rc=$?" ) &
  MP="$MP $!"
  echo "m$n started $(date +%T): $args"
  sleep 20   # stagger creates (each takes the VRF deal + delegation)
done < "$RUN/matches.txt"
while [ "$(running)" -gt 0 ]; do sleep 5; done
echo "batch done $(date +%T)"
