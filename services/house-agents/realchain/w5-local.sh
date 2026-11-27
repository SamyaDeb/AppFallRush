#!/usr/bin/env bash
# W5 on the REAL chain, locally: the fall_rush Arena program on a local Solana validator + the MagicBlock ephemeral
# rollup (mb-stack) + 2 VRF oracles, the W4 bridge (with R5's W3c shim) and the gateway (ARENA_CHAIN=bridge), all
# reused read-only from the R5 worktree (~/Downloads/cp-r5, not modified); the HOUSE AGENTS play every seat.
# One batch per call: takes scripts/heavy-lock.sh, brings the stack up, runs the matches, tears everything down and
# releases the lock (so the critical path's R5 runs can take it between batches).
#   bash realchain/w5-local.sh <label> <parallel 1|2> "<match args>" ["<match args>" …]
#   e.g. bash realchain/w5-local.sh ab1 2 "--ab llm,auto" "--ab llm,auto --swap"
# Program: R5's arena,localnet build f746af6 (sha256 61e2e840…), the one R5's full League dry run used (183/183 equal).
# Own keys / state (not R5's): ~/.config/fall-rush/arena-w5, ~/.local/state/fall-rush/arena-w5. Nothing goes to devnet
# except read-only clones of session-keys / mpl-core / the committor program (as R5).
set -uo pipefail
LABEL="$1"; PAR="$2"; shift 2
HA="$(cd "$(dirname "$0")/.." && pwd)"
R5="${W5_R5_ROOT:-$HOME/Downloads/cp-r5}"
SO="${W5_SO:-/private/tmp/claude-501/-Users-samya-Downloads-fall-rush-arena/e303826c-4db8-457d-9114-fe45f78a65a0/scratchpad/r5/f746af6-localnet.so}"
GWB="$R5/services/arena-gateway/target/debug/arena-gateway"
CFG="$HOME/.config/fall-rush/arena-w5"; STATE="$HOME/.local/state/fall-rush/arena-w5"
HENV="${W5_HOUSE_ENV:-$HOME/.config/fall-rush-arena/house-agents.env}"
GWP=8940; BRP=8941
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"; RUN="$HA/runs/realchain/$STAMP-$LABEL"
mkdir -p "$CFG" "$STATE/keys" "$STATE/logs" "$RUN"; chmod 700 "$CFG" "$STATE" "$STATE/keys"
[ "$(shasum -a 256 "$SO" | cut -c1-16)" = "61e2e840311a57a4" ] || { echo "unexpected .so"; exit 1; }
gen_kp() { [ -f "$1" ] || solana-keygen new --no-bip39-passphrase --silent --force -o "$1" >/dev/null; chmod 600 "$1"; }
gen_kp "$CFG/crank-payer.json"
[ -f "$CFG/seat-master.env" ] || (umask 077; echo "ARENA_SEAT_MASTER=$(openssl rand -hex 32)" > "$CFG/seat-master.env")
if [ ! -f "$CFG/gateway.env" ] || [ ! -f "$CFG/bridge.env" ]; then
  BT="$(openssl rand -hex 24)"
  (umask 077; printf 'ARENA_SALT_KEY=%s\nARENA_SERVICE_TOKEN=%s\nARENA_TOKEN_SECRET=%s\nARENA_BRIDGE_TOKEN=%s\n' "$(openssl rand -hex 32)" "$(openssl rand -hex 24)" "$(openssl rand -hex 32)" "$BT" > "$CFG/gateway.env")
  (umask 077; printf 'ARENA_BRIDGE_TOKEN=%s\nARENA_SEAT_MASTER_FILE=%s\nBRIDGE_CRANK_PAYER_KEYPAIR=%s\n' "$BT" "$CFG/seat-master.env" "$CFG/crank-payer.json" > "$CFG/gateway.env.tmp.bridge")
  mv "$CFG/gateway.env.tmp.bridge" "$CFG/bridge.env"; unset BT
fi
chmod 600 "$CFG"/*.env
printf '%s\n' "$@" > "$RUN/matches.txt"

exec bash "$HOME/Downloads/fall-rush-arena/scripts/heavy-lock.sh" "w5-realchain-$LABEL" -- bash "$HA/realchain/batch.sh" "$HA" "$R5" "$SO" "$GWB" "$CFG" "$STATE" "$HENV" "$GWP" "$BRP" "$RUN" "$PAR"
