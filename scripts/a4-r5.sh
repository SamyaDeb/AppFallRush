#!/usr/bin/env bash
# A4 R5 (critical path item 6): the local end-to-end harness. One command, under the heavy lock:
#   build the gateway from this tree → the local MagicBlock stack (mb-stack + 2 VRF oracles, as scripts/w3-local.sh)
#   with the given Arena .so at 7KUt…gwv4 → set-up (tools/arena-bridge/r5/setup.ts: config, maps, 2 pool arenas with
#   12 InputBufs each, delegation, DropQueue + 5 Markets, LEAD 13, treasury, the drop buyer's chips) → the bridge +
#   the gateway (ARENA_CHAIN=bridge) + N matches with scripted house seats (tools/arena-bridge/r5/driver.ts) →
#   results in docs/proof/a4/r5/<run>/ → the stack always torn down.
#
#   bash scripts/a4-r5.sh <arena.so> [--matches 3] [--parallel 2] [--kill none|mid-beat|advance-gate]
#        [--rounds full|final_only] [--seed 1] [--econ bridge|none] [--pace 1|0] [--label name] [--dry-run] [--claim]
#   (--bridge-shim is gone: the bridge itself runs the W3c build, ARENA_W3C=1, with the econ accounts on the gated
#    starts, R5 B2 / B3. --claim: after the settle checks, claim the vault Crown with the run's claim key, r5/claim.ts.)
#
# FIN-01: every run generates a throwaway house claim keypair in <run>/scratch/ (gitignored, never ~/.config/fall-rush,
# never committed); the gateway gets its public key (ARENA_HOUSE_CLAIM_PUBKEY_FILE + ARENA_HOUSE_CLAIM_PIN), so a house
# champion owes a Crown to the ArenaVault, and the driver checks VAULT + the Crown's owner = the ArenaVault PDA.
#
# The .so must be the `--features arena,localnet` build (the local VRF test queue; `--features arena` alone pins the
# devnet queue and request_deal fails on this stack). A dirty tree is refused unless --dry-run (a harness test, written
# under docs/proof/a4/r5/dryrun-*, never evidence). Secrets: ~/.config/fall-rush/arena-r5/ (0600, generated when
# missing; never printed, never in the repo; the logs are scanned for them before the run is written). State (WAL,
# gateway state, map / buyer keys): ~/.local/state/fall-rush/arena-r5/. Local only: nothing is sent to devnet (the
# session-keys, mpl-core and MagicBlock committor programs are cloned read-only from devnet into the local validator,
# as P2 / W3 do; mb-test-validator 0.14.10 ships no committor program, and a commit of the Match with its receipt goes
# through the committor's buffer accounts (program ComtrB2K…, read from the failing base transaction in dry run 3):
# ProgramAccountNotFound without it, the Match is never undelegated).
# Env: R5_GW_PROFILE (release; `test` = opt-level 2 in target/debug), R5_GATEWAY_BIN (skip the build), R5_* knobs of
# driver.ts (R5_KILL_FROM / R5_KILL_TO / R5_KILL_DELAY_MS / R5_RESTART_MS / R5_MATCH_TIMEOUT_MS / R5_PROGRAM_VERSION).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SO="${1:?usage: a4-r5.sh <arena.so> [options]}"; shift
[ -f "$SO" ] || { echo "no such .so: $SO"; exit 2; }
SO="$(cd "$(dirname "$SO")" && pwd)/$(basename "$SO")"
MATCHES=1 PARALLEL=1 KILL=none ROUNDS=full SEED=1 ECON=bridge PACE=1 LABEL="" DRY=0 CLAIM=0
while [ $# -gt 0 ]; do
  case "$1" in
    --matches) MATCHES="$2"; shift 2;; --parallel) PARALLEL="$2"; shift 2;; --kill) KILL="$2"; shift 2;;
    --rounds) ROUNDS="$2"; shift 2;; --seed) SEED="$2"; shift 2;; --econ) ECON="$2"; shift 2;; --pace) PACE="$2"; shift 2;;
    --label) LABEL="$2"; shift 2;; --dry-run) DRY=1; shift;; --claim) CLAIM=1; shift;;
    --bridge-shim) echo "--bridge-shim was removed: the bridge runs the W3c build itself (R5 B2 / B3)"; exit 2;;
    *) echo "unknown option $1"; exit 2;;
  esac
done
case "$KILL" in none|mid-beat|advance-gate) ;; *) echo "--kill none|mid-beat|advance-gate"; exit 2;; esac
case "$ROUNDS" in full|final_only) ;; *) echo "--rounds full|final_only"; exit 2;; esac
case "$ECON" in bridge|none) ;; *) echo "--econ bridge|none"; exit 2;; esac
COMMIT="$(git -C "$ROOT" rev-parse HEAD)"
DIRTY="$(git -C "$ROOT" status --porcelain --untracked-files=no)"
if [ -n "$DIRTY" ] && [ "$DRY" != 1 ]; then echo "refused: the tree is dirty (commit first, or --dry-run for a harness test):"; echo "$DIRTY"; exit 1; fi
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
NAME="${LABEL:-m${MATCHES}-p${PARALLEL}-${ROUNDS}-kill-${KILL}}"
[ "$DRY" = 1 ] && NAME="dryrun-$NAME"
RUN="$ROOT/docs/proof/a4/r5/$STAMP-$NAME-${COMMIT:0:7}"
CFG="$HOME/.config/fall-rush/arena-r5"
STATE="$HOME/.local/state/fall-rush/arena-r5"
mkdir -p "$CFG" "$STATE/keys" "$STATE/logs"; chmod 700 "$CFG" "$STATE" "$STATE/keys"

# ---- secrets (generated once, 0600; values never echoed)
gen_kp() { [ -f "$1" ] || { solana-keygen new --no-bip39-passphrase --silent --force -o "$1" >/dev/null; }; chmod 600 "$1"; }
gen_kp "$CFG/crank-payer.json"
gen_kp "$CFG/decide-payer.json"
if [ ! -f "$CFG/seat-master.env" ]; then (umask 077; echo "ARENA_SEAT_MASTER=$(openssl rand -hex 32)" > "$CFG/seat-master.env"); fi
if [ ! -f "$CFG/gateway.env" ] || [ ! -f "$CFG/bridge.env" ]; then
  BT="$(openssl rand -hex 24)"
  (umask 077; printf 'ARENA_SALT_KEY=%s\nARENA_SERVICE_TOKEN=%s\nARENA_TOKEN_SECRET=%s\nARENA_BRIDGE_TOKEN=%s\n' "$(openssl rand -hex 32)" "$(openssl rand -hex 24)" "$(openssl rand -hex 32)" "$BT" > "$CFG/gateway.env")
  (umask 077; printf 'ARENA_BRIDGE_TOKEN=%s\nARENA_SEAT_MASTER_FILE=%s\nBRIDGE_CRANK_PAYER_KEYPAIR=%s\n' "$BT" "$CFG/seat-master.env" "$CFG/crank-payer.json" > "$CFG/bridge.env")
  unset BT
fi
# a separate decision-lane payer, as the bridge asks for: the authority-writable rollup instructions go on the
# bridge's authority lane (R5 B1), so the decide payer no longer breaks request_deal / finalize_match
grep -q '^BRIDGE_DECIDE_PAYER_KEYPAIR=' "$CFG/bridge.env" || (umask 077; printf 'BRIDGE_DECIDE_PAYER_KEYPAIR=%s\n' "$CFG/decide-payer.json" >> "$CFG/bridge.env")
chmod 600 "$CFG"/*.env

exec bash /Users/samya/Downloads/fall-rush-arena/scripts/heavy-lock.sh a4-r5 -- bash -c '
set -uo pipefail
ROOT="$1"; SO="$2"; RUN="$3"; CFG="$4"; STATE="$5"; COMMIT="$6"; DRY="$7"; shift 7
MATCHES="$1" PARALLEL="$2" KILL="$3" ROUNDS="$4" SEED="$5" ECON="$6" PACE="$7" CLAIM="$8"
LOGS="$STATE/logs"; mkdir -p "$RUN"
# ---- FIN-01: a throwaway house claim key for this run (scratch is gitignored; the secret never leaves it)
SCR="$RUN/scratch"; mkdir -p "$SCR"; chmod 700 "$SCR"; printf "*\n" > "$SCR/.gitignore"
solana-keygen new --no-bip39-passphrase --silent --force -o "$SCR/house-claim-keypair.json" >/dev/null; chmod 600 "$SCR/house-claim-keypair.json"
CLAIM_PK="$(solana-keygen pubkey "$SCR/house-claim-keypair.json")"
printf "%s\n" "$CLAIM_PK" > "$SCR/house-claim.pub"; chmod 400 "$SCR/house-claim.pub"
KP="$HOME/.config/fall-rush/arena/fall_rush_arena-keypair.json"
[ "$(solana-keygen pubkey "$KP")" = "7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4" ] || { echo "arena keypair id mismatch"; exit 1; }
# ---- the gateway from this tree
GWD="$ROOT/services/arena-gateway"
if [ -n "${R5_GATEWAY_BIN:-}" ]; then GWB="$R5_GATEWAY_BIN"; else
  PROF="${R5_GW_PROFILE:-release}"; DIR=release; [ "$PROF" = release ] || DIR=debug
  echo "building the gateway (profile $PROF)…"
  (cd "$GWD" && CARGO_BUILD_JOBS=2 cargo build --profile "$PROF" --bin arena-gateway > "$LOGS/gateway-build.log" 2>&1) || { tail -30 "$LOGS/gateway-build.log"; exit 1; }
  GWB="$GWD/target/$DIR/arena-gateway"
fi
# ---- the stack
# anchored on the executable path (a shell or monitor whose command line merely mentions these names must not match)
STACK_RE="(^|/)(mb-stack|mb-test-validator|solana-test-validator|ephemeral-validator|query-filtering-service|vrf-oracle)( |$)"
if pgrep -fl "$STACK_RE" >/dev/null; then echo "a validator is already running:"; pgrep -fl "$STACK_RE"; exit 1; fi
PIDS=""
cleanup() {
  local code=$?; trap - EXIT INT TERM
  pkill -TERM -f "node --no-warnings $ROOT/tools/arena-bridge/r5/driver.ts" 2>/dev/null; pkill -TERM -f "node --no-warnings $ROOT/tools/arena-bridge/src/main.ts" 2>/dev/null; pkill -TERM -f "^$GWB" 2>/dev/null
  for p in $PIDS; do kill -TERM "$p" 2>/dev/null; done; sleep 2; for p in $PIDS; do kill -9 "$p" 2>/dev/null; done
  pkill -f "$STACK_RE" 2>/dev/null
  echo "stack stopped"; exit "$code"
}
trap cleanup EXIT INT TERM
WORK="$STATE/stack"; rm -rf "$WORK"; mkdir -p "$WORK"; cd "$WORK"
# the bridge and gateway state of this run only: fresh per run, kept across the harness kills, other runs untouched
RUN_STATE="$STATE/runs/$(basename "$RUN")"; mkdir -p "$RUN_STATE"; chmod 700 "$STATE/runs" "$RUN_STATE"
rm -f "$STATE/setup.json"
WALLET=$(solana-keygen pubkey "$HOME/.config/solana/id.json")
T0=$(date +%s)
RUST_LOG=info mb-stack --reset \
  --account mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev "$ROOT/programs/tests/fixtures/local-validator-identity-account.json" \
  --upgradeable-program "$KP" "$SO" "$WALLET" \
  --url https://api.devnet.solana.com --clone-upgradeable-program KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5 \
  --clone-upgradeable-program CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d \
  --clone-upgradeable-program ComtrB2KEaWgXsW1dhr1xYL4Ht4Bjj3gXnnL6KMdABq \
  > "$LOGS/mb-stack.log" 2>&1 < /dev/null &
PIDS="$!"
for i in $(seq 1 240); do grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" && { echo "stack ready after ${i}s"; break; }; sleep 1; done
grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" || { echo "mb-stack not ready"; tail -40 "$LOGS/mb-stack.log"; exit 1; }
VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:8899 WEBSOCKET_URL=ws://localhost:8900 RUST_LOG=info vrf-oracle > "$LOGS/vrf-base.log" 2>&1 < /dev/null &
PIDS="$PIDS $!"
VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:7799 WEBSOCKET_URL=ws://localhost:7800 RUST_LOG=info vrf-oracle > "$LOGS/vrf-er.log" 2>&1 < /dev/null &
PIDS="$PIDS $!"
sleep 3
solana airdrop 100 "$WALLET" --url http://localhost:8899 >/dev/null 2>&1 || true
cd "$ROOT"
# ---- run record (before the run: what is being tested)
node -e "
const fs=require(\"fs\"),c=require(\"crypto\");const h=f=>c.createHash(\"sha256\").update(fs.readFileSync(f)).digest(\"hex\");
fs.writeFileSync(process.argv[1]+\"/run.json\",JSON.stringify({commit:process.argv[2],dryRun:process.argv[3]===\"1\",so:{path:process.argv[4],sha256:h(process.argv[4]),bytes:fs.statSync(process.argv[4]).size},gateway:{bin:process.argv[5].replace(process.argv[6],\"\"),sha256:h(process.argv[5])},args:{matches:+process.argv[7],parallel:+process.argv[8],kill:process.argv[9],rounds:process.argv[10],seed:+process.argv[11],econ:process.argv[12],pace:process.argv[13],claim:process.argv[14]===\"1\"},houseClaimPubkey:process.argv[15],started:new Date().toISOString(),host:{node:process.version}},null,1));
" "$RUN" "$COMMIT" "$DRY" "$SO" "$GWB" "$ROOT/" "$MATCHES" "$PARALLEL" "$KILL" "$ROUNDS" "$SEED" "$ECON" "$PACE" "$CLAIM" "$CLAIM_PK"
echo "stack up in $(( $(date +%s) - T0 ))s; set-up…"
PAYERS="$(solana-keygen pubkey "$CFG/crank-payer.json"),$(solana-keygen pubkey "$CFG/decide-payer.json"),$CLAIM_PK"
R5_STATE="$STATE" R5_PAYERS="$PAYERS" node --no-warnings "$ROOT/tools/arena-bridge/r5/setup.ts" > "$RUN/setup.json" 2> "$RUN/setup.err" || { echo "set-up failed"; tail -20 "$RUN/setup.err"; exit 1; }
echo "set-up done: $(node -e "const o=require(process.argv[1]);console.log(Object.keys(o.arenas).join(\",\"), o.ms+\" ms\")" "$RUN/setup.json")"
R5_RUN_DIR="$RUN" R5_STATE="$STATE" R5_RUN_STATE="$RUN_STATE" R5_ENV_DIR="$CFG" R5_GATEWAY_BIN="$GWB" R5_MATCHES="$MATCHES" R5_PARALLEL="$PARALLEL" R5_KILL="$KILL" \
  R5_ROUNDS="$ROUNDS" R5_SEED="$SEED" R5_ECON="$ECON" R5_PACE="$PACE" R5_CLAIM="$CLAIM" \
  ARENA_LOCAL_STACK=1 R5_HOUSE_CLAIM_PUBKEY_FILE="$SCR/house-claim.pub" R5_HOUSE_CLAIM_PUBKEY="$CLAIM_PK" R5_HOUSE_CLAIM_KEYPAIR="$SCR/house-claim-keypair.json" node --no-warnings "$ROOT/tools/arena-bridge/r5/driver.ts"
RC=$?
# ---- secrets scan: no secret value may appear in anything written to the run dir
node -e "
const fs=require(\"fs\"),p=require(\"path\");const vals=[];
for (const f of [\"gateway.env\",\"bridge.env\",\"seat-master.env\"]) for (const l of fs.readFileSync(p.join(process.argv[2],f),\"utf8\").split(\"\n\")) { const m=/^[A-Z0-9_]+=(.{16,})$/.exec(l.trim()); if (m && !m[1].startsWith(\"/\")) vals.push(m[1]); }
for (const f of [p.join(process.argv[2],\"crank-payer.json\"),p.join(process.argv[2],\"decide-payer.json\"),p.join(process.argv[1],\"scratch\",\"house-claim-keypair.json\")]) vals.push(fs.readFileSync(f,\"utf8\").trim().slice(1,40));
let bad=0; for (const f of fs.readdirSync(process.argv[1])) { const fp=p.join(process.argv[1],f); if (f.endsWith(\".gz\") || !fs.statSync(fp).isFile()) continue; const t=fs.readFileSync(fp,\"utf8\"); for (const v of vals) if (t.includes(v)) { bad++; fs.writeFileSync(fp,t.split(v).join(\"[REDACTED]\")); console.log(\"SECRET FOUND AND REDACTED in\",f); } }
console.log(bad?\"secrets scan: \"+bad+\" hit(s) redacted\":\"secrets scan: clean\");
" "$RUN" "$CFG"
node -e "const fs=require(\"fs\");const r=JSON.parse(fs.readFileSync(process.argv[1]+\"/run.json\"));r.ended=new Date().toISOString();r.driverExit=+process.argv[2];r.stackLogSha256=require(\"crypto\").createHash(\"sha256\").update(fs.readFileSync(process.argv[3])).digest(\"hex\");fs.writeFileSync(process.argv[1]+\"/run.json\",JSON.stringify(r,null,1))" "$RUN" "$RC" "$LOGS/mb-stack.log"
(cd "$RUN" && find . -maxdepth 1 -type f ! -name SHA256SUMS | sed "s|^\./||" | sort | xargs shasum -a 256 > SHA256SUMS) # scratch/ (the claim key) excluded
echo "results: ${RUN#$ROOT/}"
exit $RC
' _ "$ROOT" "$SO" "$RUN" "$CFG" "$STATE" "$COMMIT" "$DRY" "$MATCHES" "$PARALLEL" "$KILL" "$ROUNDS" "$SEED" "$ECON" "$PACE" "$CLAIM"
