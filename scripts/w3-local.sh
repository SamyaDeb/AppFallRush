#!/usr/bin/env bash
# Arena W3 R4: the local MagicBlock stack (mb-stack + 2 VRF oracles, as scripts/p2-local.sh) with the Arena program
# built for it (`--features arena,localnet`: own id 7KUt…gwv4, gated mode, the local VRF test queue), runs a command
# against it, always tears the stack down. Takes this repo's heavy lock itself (build + stack = heavy).
#   bash scripts/w3-local.sh '<cmd>'          e.g. 'cd tools/arena-w3 && FR_PROGRAM=arena node … run-gated.ts'
# Local only: nothing goes to devnet (the session-keys program is cloned read-only from devnet, as P2 does; so are
# Metaplex Core CoRE… (the Crown / capsule assets) and MagicBlock's committor ComtrB2K…, as scripts/a4-r5.sh:
# mb-test-validator 0.14.10 ships no committor, and a Match committed with its receipt goes through the committor's
# buffer accounts, ProgramAccountNotFound without it; A4 §9.5 S1).
# The program keypair: programs/target/deploy/fall_rush_arena-keypair.json (gitignored), restored from the backup
# ~/.config/fall-rush/arena/ when missing. Never printed, never committed.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CMD="${1:?command required}"
exec bash "$ROOT/scripts/heavy-lock.sh" w3-local -- bash -c '
set -uo pipefail
ROOT="$1"; CMD="$2"
PROG="$ROOT/programs"; LOGS="$ROOT/.w3-logs"; mkdir -p "$LOGS"
KP="$PROG/target/deploy/fall_rush_arena-keypair.json"
mkdir -p "$PROG/target/deploy"
if [ ! -f "$KP" ]; then cp "$HOME/.config/fall-rush/arena/fall_rush_arena-keypair.json" "$KP"; chmod 600 "$KP"; fi
[ "$(solana-keygen pubkey "$KP")" = "7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4" ] || { echo "arena keypair id mismatch"; exit 1; }
cd "$PROG"
if [ "${W3_NO_BUILD:-0}" != 1 ] || [ ! -f target/arena-local/fall_rush.so ]; then
  CARGO_BUILD_JOBS=2 cargo build-sbf --manifest-path fall_rush/Cargo.toml --features arena,localnet --sbf-out-dir target/arena-local > "$LOGS/build.log" 2>&1 || { tail -30 "$LOGS/build.log"; exit 1; }
fi
SO="$PROG/target/arena-local/fall_rush.so"
echo "arena (localnet) .so: $(shasum -a 256 "$SO" | cut -c1-16) $(stat -f %z "$SO") B"
STACK_RE="mb-stack|mb-test-validator|solana-test-validator|ephemeral-validator|query-filtering-service|vrf-oracle"
if pgrep -fl "$STACK_RE" >/dev/null; then echo "a validator is already running:"; pgrep -fl "$STACK_RE"; exit 1; fi
PIDS=""
cleanup() {
  local code=$?; trap - EXIT INT TERM
  for p in $PIDS; do kill -TERM "$p" 2>/dev/null; done; sleep 2; for p in $PIDS; do kill -9 "$p" 2>/dev/null; done
  for n in mb-stack mb-test-validator solana-test-validator ephemeral-validator query-filtering-service vrf-oracle; do pkill -f "$n" 2>/dev/null; done
  echo "stack stopped"; exit "$code"
}
trap cleanup EXIT INT TERM
rm -rf ./magicblock-test-storage ./test-ledger
WALLET=$(solana-keygen pubkey "$HOME/.config/solana/id.json")
RUST_LOG=info mb-stack --reset \
  --account mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev "$PROG/tests/fixtures/local-validator-identity-account.json" \
  --upgradeable-program "$KP" "$SO" "$WALLET" \
  --url https://api.devnet.solana.com --clone-upgradeable-program KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5 \
  --clone-upgradeable-program CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d \
  --clone-upgradeable-program ComtrB2KEaWgXsW1dhr1xYL4Ht4Bjj3gXnnL6KMdABq \
  > "$LOGS/mb-stack.log" 2>&1 < /dev/null &
PIDS="$!"
for i in $(seq 1 240); do
  grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" && { echo "stack ready after ${i}s"; break; }
  sleep 1
done
grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" || { echo "mb-stack not ready"; tail -40 "$LOGS/mb-stack.log"; exit 1; }
VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:8899 WEBSOCKET_URL=ws://localhost:8900 RUST_LOG=info vrf-oracle > "$LOGS/vrf-base.log" 2>&1 < /dev/null &
PIDS="$PIDS $!"
VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:7799 WEBSOCKET_URL=ws://localhost:7800 RUST_LOG=info vrf-oracle > "$LOGS/vrf-er.log" 2>&1 < /dev/null &
PIDS="$PIDS $!"
sleep 3
solana airdrop 100 "$WALLET" --url http://localhost:8899 >/dev/null 2>&1 || true
cd "$ROOT"
export P2_NET=local FR_PROGRAM=arena
bash -c "$CMD"
' _ "$ROOT" "$CMD"
