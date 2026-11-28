#!/usr/bin/env bash
# Phase C1 on the REAL local chain (doc 20 §3): the current tree's stack as scripts/a4-r5.sh brings it up (mb-stack +
# 2 VRF oracles, tools/arena-bridge/r5/setup.ts, the bridge with ARENA_W3C=1, the gateway from this worktree with
# ARENA_CHAIN=bridge, real-time pace), then two matches at once on the two pool arenas:
#   step3: 12 house LLM seats (persona tiers as configured) + the narrated house caster, created on the internal API;
#   gate:  a lobby opened on the PUBLIC API by a skills/fall-rush-agent template (harness/play-gateway.mjs, measured
#          against Byte's call budget), the other 11 seats house LLM agents, the narrated house caster.
# HOUSE_CHAIN_CLAIMS is forced off (a local validator is not "Solana" for viewers): the caster must not claim it.
# Takes scripts/heavy-lock.sh itself (one batch file run as `bash <file>`, never `bash -c`); do not wrap it.
#   bash realchain/c1-local.sh <arena,localnet .so> [agent template]
# Own keys / state (generated when missing, 0600, never printed): ~/.config/fall-rush/arena-c1,
# ~/.local/state/fall-rush/arena-c1. Nothing is sent to devnet except the read-only program clones (as a4-r5.sh).
set -uo pipefail
SO_IN="${1:?usage: c1-local.sh <arena,localnet .so> [agent.mjs]}"
HA="$(cd "$(dirname "$0")/.." && pwd)"; ROOT="$(cd "$HA/../.." && pwd)"
AGENT="${2:-$ROOT/skills/fall-rush-agent/templates/bully.mjs}"
GWB="$ROOT/services/arena-gateway/target/debug/arena-gateway"
[ -x "$GWB" ] || { echo "build the gateway first: (cd services/arena-gateway && CARGO_BUILD_JOBS=2 cargo build --bin arena-gateway)"; exit 2; }
CFG="$HOME/.config/fall-rush/arena-c1"; STATE="$HOME/.local/state/fall-rush/arena-c1"
HENV="${C1_HOUSE_ENV:-$HOME/.config/fall-rush-arena/house-agents.env}"
GWP=8940; BRP=8941
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"; RUN="$HA/runs/realchain/$STAMP-c1"
mkdir -p "$CFG" "$STATE/keys" "$STATE/logs" "$RUN"; chmod 700 "$CFG" "$STATE" "$STATE/keys"
SO="$STATE/arena-localnet.so"; cp "$SO_IN" "$SO"
gen_kp() { [ -f "$1" ] || solana-keygen new --no-bip39-passphrase --silent --force -o "$1" >/dev/null; chmod 600 "$1"; }
gen_kp "$CFG/crank-payer.json"; gen_kp "$CFG/decide-payer.json"
[ -f "$CFG/seat-master.env" ] || (umask 077; echo "ARENA_SEAT_MASTER=$(openssl rand -hex 32)" > "$CFG/seat-master.env")
if [ ! -f "$CFG/gateway.env" ] || [ ! -f "$CFG/bridge.env" ]; then
  BT="$(openssl rand -hex 24)"
  (umask 077; printf 'ARENA_SALT_KEY=%s\nARENA_SERVICE_TOKEN=%s\nARENA_TOKEN_SECRET=%s\nARENA_BRIDGE_TOKEN=%s\n' "$(openssl rand -hex 32)" "$(openssl rand -hex 24)" "$(openssl rand -hex 32)" "$BT" > "$CFG/gateway.env")
  (umask 077; printf 'ARENA_BRIDGE_TOKEN=%s\nARENA_SEAT_MASTER_FILE=%s\nBRIDGE_CRANK_PAYER_KEYPAIR=%s\nBRIDGE_DECIDE_PAYER_KEYPAIR=%s\n' "$BT" "$CFG/seat-master.env" "$CFG/crank-payer.json" "$CFG/decide-payer.json" > "$CFG/bridge.env")
  unset BT
fi
chmod 600 "$CFG"/*.env
{ echo "commit $(git -C "$ROOT" rev-parse HEAD)"; echo "so $(shasum -a 256 "$SO" | cut -d' ' -f1) $(stat -f %z "$SO") B (from $SO_IN)";
  echo "gateway $(shasum -a 256 "$GWB" | cut -d' ' -f1) (debug, this worktree)"; echo "agent ${AGENT#$ROOT/}"; } > "$RUN/run.txt"
exec bash "$ROOT/scripts/heavy-lock.sh" "c1-realchain" -- bash "$HA/realchain/c1-batch.sh" "$HA" "$ROOT" "$SO" "$GWB" "$CFG" "$STATE" "$HENV" "$GWP" "$BRP" "$RUN" "$AGENT"
