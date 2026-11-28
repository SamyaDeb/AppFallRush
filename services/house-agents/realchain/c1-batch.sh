#!/usr/bin/env bash
# One C1 real-chain batch, run by c1-local.sh under scripts/heavy-lock.sh (its own file: a `bash -c '<text>'` waiter
# naming the stack binaries counts as a blocker and deadlocks the queue). Stack as scripts/a4-r5.sh, then step3 + gate.
# args: HA ROOT SO GWB CFG STATE HENV GWP BRP RUN AGENT
set -uo pipefail
HA="$1"; ROOT="$2"; SO="$3"; GWB="$4"; CFG="$5"; STATE="$6"; HENV="$7"; GWP="$8"; BRP="$9"; RUN="${10}"; AGENT="${11}"
LOGS="$RUN"; KP="$HOME/.config/fall-rush/arena/fall_rush_arena-keypair.json"
[ "$(solana-keygen pubkey "$KP")" = "7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4" ] || { echo "arena keypair id mismatch"; exit 1; }
STACK_RE="(^|/)(mb-stack|mb-test-validator|solana-test-validator|ephemeral-validator|query-filtering-service|vrf-oracle)( |$)"
for i in $(seq 1 60); do pgrep -f "$STACK_RE" >/dev/null || break; sleep 1; done
if pgrep -f "$STACK_RE" >/dev/null; then echo "a validator is already running (another session?)"; exit 1; fi
PIDS=""; MP=""
cleanup() {
  local code=$?; trap - EXIT INT TERM
  for p in ${MP:-}; do kill -TERM "$p" 2>/dev/null; done
  pkill -TERM -f "realchain/gate-agent.mjs" 2>/dev/null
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
    --account mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev "$ROOT/programs/tests/fixtures/local-validator-identity-account.json" \
    --upgradeable-program "$KP" "$SO" "$WALLET" \
    --url https://api.devnet.solana.com --clone-upgradeable-program KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5 \
    --clone-upgradeable-program CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d \
    --clone-upgradeable-program ComtrB2KEaWgXsW1dhr1xYL4Ht4Bjj3gXnnL6KMdABq \
    > "$LOGS/mb-stack.log" 2>&1 < /dev/null &
  PIDS="$!"
  for i in $(seq 1 240); do grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" && break; sleep 1; done
  grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" && break
  echo "stack attempt $attempt failed"
  for p in $PIDS; do kill -TERM "$p" 2>/dev/null; done; PIDS=""; pkill -f "$STACK_RE" 2>/dev/null; sleep 10
done
grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" || { echo "stack not ready after 3 tries"; tail -30 "$LOGS/mb-stack.log"; exit 1; }
VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:8899 WEBSOCKET_URL=ws://localhost:8900 RUST_LOG=info vrf-oracle > "$LOGS/vrf-base.log" 2>&1 < /dev/null &
PIDS="$PIDS $!"
VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:7799 WEBSOCKET_URL=ws://localhost:7800 RUST_LOG=info vrf-oracle > "$LOGS/vrf-er.log" 2>&1 < /dev/null &
PIDS="$PIDS $!"
sleep 3
solana airdrop 100 "$WALLET" --url http://localhost:8899 >/dev/null 2>&1 || true
echo "stack up in $(( $(date +%s) - T0 ))s"
cd "$ROOT"
PAYERS="$(solana-keygen pubkey "$CFG/crank-payer.json"),$(solana-keygen pubkey "$CFG/decide-payer.json")"
R5_STATE="$STATE" R5_PAYERS="$PAYERS" node --no-warnings "$ROOT/tools/arena-bridge/r5/setup.ts" > "$RUN/setup.json" 2> "$RUN/setup.err" || { echo "set-up failed"; tail -20 "$RUN/setup.err"; exit 1; }
cp "$RUN/setup.json" "$STATE/setup.json"
echo "set-up done $(date +%T)"
mkdir -p "$STATE/bridge-data" "$STATE/gw-state"; chmod 700 "$STATE/bridge-data" "$STATE/gw-state"
( cd "$ROOT" && ARENA_W3C=1 ARENA_BRIDGE_ENV_FILE="$CFG/bridge.env" ARENA_IDS=5,6 ARENA_PROGRAM_VERSION=1.2 ARENA_BRIDGE_DATA="$STATE/bridge-data" \
  ARENA_BRIDGE_PORT=$BRP ARENA_GATEWAY_URL=http://127.0.0.1:$GWP ARENA_NET=local \
  exec node --no-warnings "$ROOT/tools/arena-bridge/src/main.ts" > "$RUN/bridge.log" 2>&1 ) &
PIDS="$PIDS $!"
( set -a; . "$CFG/gateway.env"; set +a; cd "$ROOT" && ARENA_CHAIN=bridge ARENA_LOCAL_STACK=1 ARENA_BRIDGE_URL=http://127.0.0.1:$BRP ARENA_ER_RPC_URL=http://127.0.0.1:7799 \
  ARENA_MAPS_DIR="$ROOT/maps" ARENA_STATE_DIR="$STATE/gw-state" ARENA_BIND=127.0.0.1:$GWP ARENA_PUBLIC_URL=http://127.0.0.1:$GWP ARENA_PACE=1 \
  ARENA_SEAT_FILL=house ARENA_LOBBY_MS=30000 exec "$GWB" > "$RUN/gateway.log" 2>&1 ) &
PIDS="$PIDS $!"
for i in $(seq 1 60); do curl -sf http://127.0.0.1:$BRP/healthz >/dev/null && curl -sf http://127.0.0.1:$GWP/healthz >/dev/null && break; sleep 1; done
curl -s http://127.0.0.1:$GWP/healthz; echo
cd "$HA"
export ARENA_GATEWAY_URL=http://127.0.0.1:$GWP HOUSE_DAILY_USD_CAP="${HOUSE_DAILY_USD_CAP:-15}" HOUSE_MAX_LLM_CALLS=0 HOUSE_MAX_MATCHES_PER_HOUR=0 \
  HOUSE_DAILY_TOKEN_BUDGET=0 HOUSE_LOG=json HOUSE_STATE_DIR=runs HOUSE_FALLBACK=auto HOUSE_CHAIN_CLAIMS=0
# step 3: all-LLM house match + narrated caster (internal create)
( node_modules/.bin/tsx src/main.ts match --env "$CFG/gateway.env,$HENV" --rounds full --brain llm --caster llm --transcript "$RUN/caster-step3.jsonl" --out "$RUN/step3.json" > /dev/null 2> "$RUN/step3.log"; echo "step3 done $(date +%T) rc=$?" ) &
MP="$!"; echo "step3 started $(date +%T)"
sleep 30   # stagger the creates (each takes the VRF deal + delegation)
# step 4 (gate): the outside agent opens a lobby on the public API; the house runner + caster join its world
G="$RUN/gate"; mkdir -p "$G"
( node --no-warnings realchain/gate-agent.mjs "$AGENT" "http://127.0.0.1:$GWP" "$G" > "$G/agent.out" 2>&1; echo "gate agent done $(date +%T) rc=$?" ) &
MP="$MP $!"
for i in $(seq 1 60); do [ -f "$G/world.txt" ] && break; sleep 1; done
if [ -f "$G/world.txt" ]; then
  W="$(cat "$G/world.txt")"; echo "gate lobby $W $(date +%T)"
  ( node_modules/.bin/tsx src/main.ts match --env "$CFG/gateway.env,$HENV" --world "$W" --brain llm --caster llm --transcript "$RUN/caster-gate.jsonl" --out "$RUN/gate.json" > /dev/null 2> "$RUN/gate.log"; echo "gate house done $(date +%T) rc=$?" ) &
  MP="$MP $!"
else
  echo "gate: no lobby opened"; tail -5 "$G/agent.out"
fi
running() { local c=0; for p in $MP; do kill -0 "$p" 2>/dev/null && c=$((c+1)); done; echo $c; }
while [ "$(running)" -gt 0 ]; do sleep 5; done
curl -s "http://127.0.0.1:$GWP/metrics" > "$RUN/gateway-metrics.txt" 2>/dev/null
echo "batch done $(date +%T)"
# secrets scan: no secret value from the env files / keypairs may appear in anything written to the run dir
node --no-warnings - "$RUN" "$CFG" "$HENV" <<'JS'
const fs = require("fs"), p = require("path");
const [run, cfg, henv] = process.argv.slice(2);
const vals = [];
for (const f of [p.join(cfg, "gateway.env"), p.join(cfg, "bridge.env"), p.join(cfg, "seat-master.env"), henv])
  for (const l of fs.readFileSync(f, "utf8").split("\n")) { const m = /^[A-Z0-9_]+=(.{16,})$/.exec(l.trim()); if (m && !m[1].startsWith("/")) vals.push(m[1]); }
for (const f of ["crank-payer.json", "decide-payer.json"]) vals.push(fs.readFileSync(p.join(cfg, f), "utf8").trim().slice(1, 40));
let bad = 0;
const walk = (d) => { for (const f of fs.readdirSync(d)) { const fp = p.join(d, f); const st = fs.statSync(fp); if (st.isDirectory()) walk(fp); else if (!f.endsWith(".gz")) {
  let t = fs.readFileSync(fp, "utf8"), hit = false; for (const v of vals) if (t.includes(v)) { hit = true; bad++; t = t.split(v).join("[REDACTED]"); }
  if (/sk-ant-[A-Za-z0-9_-]{8,}/.test(t)) { hit = true; bad++; t = t.replace(/sk-ant-[A-Za-z0-9_-]+/g, "[REDACTED]"); }
  if (hit) { fs.writeFileSync(fp, t); console.log("SECRET FOUND AND REDACTED in", p.relative(run, fp)); } } } };
walk(run);
console.log(bad ? `secrets scan: ${bad} hit(s) redacted` : "secrets scan: clean");
JS
