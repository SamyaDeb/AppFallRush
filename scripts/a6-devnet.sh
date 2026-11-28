#!/usr/bin/env bash
# A6 (doc 19 Phase F step 2): deploy fall_rush_arena to devnet + the R5 set-up (config, maps, 2 pool arenas, econ,
# delegation to devnet-as, treasury). The plan and its numbers: docs/proof/A6-devnet-plan.md.
#
#   scripts/a6-devnet.sh [--dry-run]            (default) print every transaction, in order, with signer ROLES, the
#                                               accounts it creates, rent + fee each, the totals. Sends nothing; the
#                                               only network use is read-only (getMinimumBalanceForRentExemption).
#   scripts/a6-devnet.sh --dry-run --offline    the same from the recorded rent table (docs/proof/a6/rent-devnet.json)
#   A6_APPROVED=<file> scripts/a6-devnet.sh --execute
#                                               the real thing. Refused unless the approval file (written by the owner)
#                                               names this exact commit and a SOL budget ≥ the plan's, the tree is
#                                               clean, every guard below passes and every paying wallet holds its peak.
# Options: --so <path> (default programs/target/deploy/fall_rush_arena.so) | --so-bytes N (dry run only),
#          --arenas 1,2   --matches 10
# Approval file (plain text, owner-written, e.g. ~/.config/fall-rush/arena-devnet/a6-approved.txt):
#   commit=<40-hex commit this script runs at>
#   budget_sol=<the devnet SOL the owner allows for the whole run>
#   so_sha256=<sha256 of the .so the owner approved (shasum -a 256)>
#   keep_sol_<role>=<SOL>   (optional, one line per role; roles deployer, game-authority, decide-payer, crank-payer,
#                           house-claim) lowers that wallet's keep above its peak (need = peak + keep). Only lowers,
#                           never below 0; decide-payer never below 0.3 (the bridge's top-up rule needs headroom during
#                           matches). Printed in the plan and recorded in the run log. The dry run takes the same as
#                           A6_KEEP="deployer=0.005,game-authority=0.01"; --execute reads ONLY the approval file.
# Wallet paths (never printed beyond the path; never read here except by the solana CLI / setup.ts on --execute):
#   A6_WALLETS (default ~/.config/fall-rush/arena-devnet), A6_DEPLOYER, A6_PROGRAM_KEYPAIR, A6_GAME_AUTHORITY,
#   A6_DECIDE_PAYER, A6_CRANK_PAYER, A6_SEAT_MASTER, A6_HOUSE_CLAIM_PUB. RPC: A6_BASE_RPC, A6_ER_RPC (devnet only).
# Exit codes: 0 ok · 2 usage · 3 refused (approval / guard) · 4 a wallet below its peak · other = a failed step.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

LIVE_PID=4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4        # the live Fall Rush program: never touched
PID=7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4             # the Arena program (fall_rush --features arena)
VALIDATOR=MAS1Dt9qreoRMQ14YQuhg8UTZMMzDdKhmkZMECCzk57        # devnet-as (tools/keeper/lib.ts)
DEVNET_GENESIS=EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG   # Solana devnet getGenesisHash
MAXLEN=1500000
TREASURY_LAMPORTS=100000000
W=${A6_WALLETS:-$HOME/.config/fall-rush/arena-devnet}
DEPLOYER=${A6_DEPLOYER:-$W/deployer.json}
PROGRAM_KP=${A6_PROGRAM_KEYPAIR:-$HOME/.config/fall-rush/arena/fall_rush_arena-keypair.json}
GA=${A6_GAME_AUTHORITY:-$HOME/.config/fall-rush/devnet-game-authority.json}
DECIDE=${A6_DECIDE_PAYER:-$W/bridge-decide-payer.json}
CRANK=${A6_CRANK_PAYER:-$W/bridge-crank-payer.json}
SEAT=${A6_SEAT_MASTER:-$W/seat-master.env}
HOUSE=${A6_HOUSE_CLAIM_PUB:-$W/house-claim.pub}
BASE_RPC=${A6_BASE_RPC:-https://api.devnet.solana.com}
ER_RPC=${A6_ER_RPC:-https://devnet-as.magicblock.app}
STATE=${A6_STATE:-$HOME/.local/state/fall-rush/arena-devnet}
SO=programs/target/deploy/fall_rush_arena.so
SO_BYTES=""
ARENAS=1,2
MATCHES=10
MODE=dry
OFFLINE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) MODE=dry ;;
    --execute) MODE=exec ;;
    --offline) OFFLINE=1 ;;
    --so) SO=$2; shift ;;
    --so-bytes) SO_BYTES=$2; shift ;;
    --arenas) ARENAS=$2; shift ;;
    --matches) MATCHES=$2; shift ;;
    -h|--help) sed -n '2,22p' "$0"; exit 0 ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
  shift
done
KEEPSPEC=""
PLAN=(node tools/arena-bridge/r5/plan.ts --max-len "$MAXLEN" --arenas "$ARENAS" --matches "$MATCHES")
if [ -n "$SO_BYTES" ]; then
  [ "$MODE" = exec ] && { echo "--so-bytes is for the dry run; --execute measures the real .so" >&2; exit 2; }
  PLAN+=(--so-bytes "$SO_BYTES")
elif [ -f "$SO" ]; then PLAN+=(--so "$SO")
else PLAN+=(--so-bytes 1405008); fi           # docs/proof/a7/p2/builds.txt @ d02e9df
if [ "$OFFLINE" = 1 ]; then PLAN+=(--rent file:docs/proof/a6/rent-devnet.json); else PLAN+=(--rent rpc --rpc "$BASE_RPC"); fi
if [ "$MODE" = dry ] && [ -n "${A6_KEEP:-}" ]; then PLAN+=(--keep "$A6_KEEP"); fi
refuse() { echo "REFUSED: $*" >&2; exit 3; }
have() { if [ -e "$1" ]; then echo "present"; else echo "MISSING"; fi; }

wallets() {
  echo "# wallet roles (paths only; existence checked, contents never read here)"
  printf '  %-15s %-8s %s\n' deployer "$(have "$DEPLOYER")" "$DEPLOYER   (pays the deploy + config; = upgrade authority)"
  printf '  %-15s %-8s %s\n' program-id "$(have "$PROGRAM_KP")" "$PROGRAM_KP   (must derive $PID)"
  printf '  %-15s %-8s %s\n' game-authority "$(have "$GA")" "$GA   (config game authority = bridge authority; pays the set-up)"
  printf '  %-15s %-8s %s\n' decide-payer "$(have "$DECIDE")" "$DECIDE   (bridge decision lane + Solana lane fee payer)"
  printf '  %-15s %-8s %s\n' crank-payer "$(have "$CRANK")" "$CRANK   (bridge crank lane, rollup only)"
  printf '  %-15s %-8s %s\n' seat-master "$(have "$SEAT")" "$SEAT   (32-byte HKDF master, CP-03; holds no SOL)"
  printf '  %-15s %-8s %s\n' house-claim "$(have "$HOUSE")" "$HOUSE   (FIN-01: ONE public key of the claim-only wallet)"
}
commands() {
  local slot_ms=$1
  echo "# commands --execute runs, in order (after every check passes)"
  echo "  1. solana program deploy $SO --program-id $PROGRAM_KP --max-len $MAXLEN --upgrade-authority $DEPLOYER -k $DEPLOYER -u $BASE_RPC --use-rpc --max-sign-attempts 60"
  echo "  2. R5_NET=devnet R5_ADMIN=$DEPLOYER R5_AUTHORITY=$GA R5_VALIDATOR=$VALIDATOR R5_BASE_RPC=$BASE_RPC R5_ER_RPC=$ER_RPC R5_SLOT_MS=$slot_ms R5_TREASURY_LAMPORTS=$TREASURY_LAMPORTS R5_ARENAS=$ARENAS R5_PARTS=1 R5_LEAD=13 R5_STATE=$STATE node tools/arena-bridge/r5/setup.ts"
  echo "  3. solana program show $PID -u $BASE_RPC; solana program show --buffers -k $DEPLOYER -u $BASE_RPC (expect no buffer left)"
  echo "  never: anchor keys sync, an airdrop, the live program $LIVE_PID, fallrush.fun"
}

if [ "$MODE" = dry ]; then
  echo "# scripts/a6-devnet.sh --dry-run: NOTHING IS SENT. program $PID on $BASE_RPC, rollup $ER_RPC (validator $VALIDATOR)"
  wallets
  echo
  "${PLAN[@]}"
  echo
  commands "<measured devnet-as slot ms, re-sampled by --execute>"
  echo "# to run: the owner writes the approval file (commit=<HEAD>, budget_sol=<N>, so_sha256=<sha256 of the .so>), then A6_APPROVED=<file> scripts/a6-devnet.sh --execute"
  exit 0
fi

# ------------------------------------------------------------------ --execute: every check before anything is sent
# (the only network use before the deploy is read-only: getGenesisHash, getAccountInfo, getBalance, getSlot)
rpc() { curl -s -m 15 "$1" -H 'content-type: application/json' -d "$2"; }
# prints .result (or .result.value with "value") of a JSON-RPC reply; nothing on an error body
jres() { node -e 'let s="";process.stdin.on("data",(c)=>s+=c).on("end",()=>{try{const j=JSON.parse(s);let v=j.result;if(process.argv[1]==="value")v=v===undefined?undefined:(v&&v.value);if(v===undefined)process.exit(0);console.log(typeof v==="object"?JSON.stringify(v):v)}catch{}})' "${1:-}"; }
real() { node -e 'try{console.log(require("fs").realpathSync(process.argv[1]))}catch{console.log(process.argv[1])}' "$1"; }
now_ms() { node -e 'console.log(Date.now())'; }
[ -n "${A6_APPROVED:-}" ] || refuse "--execute needs A6_APPROVED=<approval file written by the owner> (commit=<hash>, budget_sol=<N>, so_sha256=<hash>)"
[ -f "$A6_APPROVED" ] || refuse "approval file $A6_APPROVED does not exist"
A_COMMIT=$(sed -n 's/^commit=\([0-9a-f]\{40\}\)[[:space:]]*$/\1/p' "$A6_APPROVED" | head -1)
A_BUDGET=$(sed -n 's/^budget_sol=\([0-9][0-9]*\(\.[0-9]*\)\{0,1\}\)[[:space:]]*$/\1/p' "$A6_APPROVED" | head -1)
A_SHA=$(sed -n 's/^so_sha256=\([0-9a-f]\{64\}\)[[:space:]]*$/\1/p' "$A6_APPROVED" | head -1)
[ -n "$A_COMMIT" ] || refuse "approval file: no commit=<40 hex> line"
[ -n "$A_BUDGET" ] || refuse "approval file: no budget_sol=<number> line"
[ -n "$A_SHA" ] || refuse "approval file: no so_sha256=<64 hex> line"
KEEPSPEC=$(sed -n 's/^keep_sol_\([^=[:space:]]*\)=\(.*[^[:space:]]\)[[:space:]]*$/\1=\2/p' "$A6_APPROVED" | paste -sd, -)
[ -z "$KEEPSPEC" ] || PLAN+=(--keep "$KEEPSPEC")
[ -f "$SO" ] || refuse "no .so at $SO (build it at the approved commit first)"
SO_SIZE=$(wc -c < "$SO" | tr -d ' ')
[ "$SO_SIZE" -le "$MAXLEN" ] || refuse ".so is $SO_SIZE B, over --max-len $MAXLEN"
SO_SHA=$(shasum -a 256 "$SO" | cut -d' ' -f1)
[ "$SO_SHA" = "$A_SHA" ] || refuse ".so sha256 $SO_SHA is not the approved $A_SHA"
node tools/arena-bridge/r5/plan.ts --so-check "$SO" || refuse "the .so is not an Arena build (above)"
NEED=$("${PLAN[@]}" --budget) || refuse "the plan could not be computed (a keep override in the approval file refused: see above)"
node -e 'process.exit(Math.round(Number(process.argv[1]) * 1e9) >= Number(process.argv[2]) ? 0 : 1)' "$A_BUDGET" "$NEED" \
  || refuse "approved budget $A_BUDGET SOL is below the plan's $(node -e 'console.log((Number(process.argv[1])/1e9).toFixed(6))' "$NEED") SOL"
HEAD=$(git rev-parse HEAD)
[ "$A_COMMIT" = "$HEAD" ] || refuse "approval names commit $A_COMMIT, this checkout is $HEAD"
[ -z "$(git status --porcelain --untracked-files=no)" ] || refuse "the working tree has uncommitted changes"
case "$BASE_RPC$ER_RPC" in *mainnet*|*fallrush.fun*) refuse "RPC must be devnet / devnet-as" ;; esac
case "$ER_RPC" in *devnet*) ;; *) refuse "A6_ER_RPC must be a devnet rollup endpoint" ;; esac
GEN=$(rpc "$BASE_RPC" '{"jsonrpc":"2.0","id":1,"method":"getGenesisHash"}' | jres) || GEN=""
[ "$GEN" = "$DEVNET_GENESIS" ] || refuse "the base RPC's genesis hash is '${GEN:-unreadable}', not Solana devnet's $DEVNET_GENESIS"
# the roles this run uses: the set-up always; the bridge's payers and the house claim wallet when matches are budgeted
ROLES=("deployer:$DEPLOYER" "program-id:$PROGRAM_KP" "game-authority:$GA")
[ "$MATCHES" -gt 0 ] && ROLES+=("decide-payer:$DECIDE" "crank-payer:$CRANK" "house-claim:$HOUSE")
for rf in "${ROLES[@]}"; do
  role=${rf%%:*}; f=${rf#*:}; r=$(real "$f")
  case "$r/" in "$HOME/Downloads/FallRush/"*|*/Downloads/FallRush/*) refuse "$role $f resolves under ~/Downloads/FallRush ($r)" ;; esac
  [ -f "$r" ] || refuse "missing $role file $f"
done
command -v solana >/dev/null && command -v solana-keygen >/dev/null || refuse "solana CLI not found"
[ "$(solana-keygen pubkey "$PROGRAM_KP")" = "$PID" ] || refuse "$PROGRAM_KP does not derive $PID"
[ "$PID" != "$LIVE_PID" ] || refuse "the live program id"
for f in "$DEPLOYER" "$GA"; do [ "$(solana-keygen pubkey "$f")" != "$PID" ] || refuse "a wallet equals the program keypair"; done
EXISTS=$(rpc "$BASE_RPC" "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getAccountInfo\",\"params\":[\"$PID\",{\"encoding\":\"base64\",\"dataSlice\":{\"offset\":0,\"length\":0}}]}" | jres value) || EXISTS=""
[ -n "$EXISTS" ] || refuse "cannot read $PID on $BASE_RPC"
[ "$EXISTS" = null ] || refuse "$PID already exists on devnet: this script only does the first deploy (an upgrade is a separate, approved step)"
lamports() { case "$1" in ''|*[!0-9]*) echo "x" ;; *) echo "$1" ;; esac; }
bal() { lamports "$( { solana balance --lamports -u "$BASE_RPC" -k "$1" 2>/dev/null || true; } | awk '{print $1}')"; }
balpub() { lamports "$( { solana balance --lamports -u "$BASE_RPC" "$1" 2>/dev/null || true; } | awk '{print $1}')"; }
B_DEP=$(bal "$DEPLOYER"); B_GA=$(bal "$GA")
CHECK="deployer=$B_DEP,game-authority=$B_GA"
if [ "$MATCHES" -gt 0 ]; then
  HOUSE_PK=$(tr -d '[:space:]' < "$HOUSE")
  case "$HOUSE_PK" in *[!1-9A-HJ-NP-Za-km-z]*|'') refuse "$HOUSE does not hold one base58 public key" ;; esac
  CHECK="$CHECK,decide-payer=$(bal "$DECIDE"),crank-payer=$(bal "$CRANK"),house-claim=$(balpub "$HOUSE_PK")"
fi
case "$CHECK" in *=x*) refuse "a balance could not be read ($CHECK)" ;; esac
"${PLAN[@]}" --check "$CHECK" || { echo "STOPPED: a wallet holds less than its need (above); nothing was sent" >&2; exit 4; }
# re-measure the rollup slot time (read-only, 20 s) for set_arena(slot_ms); refuse anything but an integer 1..255
SLOT='{"jsonrpc":"2.0","id":1,"method":"getSlot"}'
s0=$(rpc "$ER_RPC" "$SLOT" | jres) || s0=""; t0=$(now_ms)
sleep 20
s1=$(rpc "$ER_RPC" "$SLOT" | jres) || s1=""; t1=$(now_ms)
SLOT_MS=$(node -e 'const [a,b,c,d]=process.argv.slice(1).map(Number);const ok=[a,b,c,d].every(Number.isSafeInteger)&&c>a&&d>b;process.stdout.write(ok?String(Math.round((d-b)/(c-a))):"")' "$s0" "$t0" "$s1" "$t1")
case "$SLOT_MS" in ''|*[!0-9]*) refuse "rollup slot time unreadable (getSlot: '$s0' then '$s1'); nothing was sent" ;; esac
[ "$SLOT_MS" -ge 1 ] && [ "$SLOT_MS" -le 255 ] || refuse "rollup slot time $SLOT_MS ms is outside 1..255; nothing was sent"
LOG=docs/proof/a6/execute-$(date -u +%Y%m%dT%H%M%SZ)-$(git rev-parse --short HEAD).log
mkdir -p docs/proof/a6
{
  echo "# a6-devnet --execute at $HEAD, .so $SO_SIZE B sha256 $SO_SHA, budget $A_BUDGET SOL"
  echo "# rollup slot $SLOT_MS ms (re-measured); balances before: $CHECK"
  echo "# keep overrides (approval file): ${KEEPSPEC:-none}"
  commands "$SLOT_MS"
} | tee "$LOG"
solana program deploy "$SO" --program-id "$PROGRAM_KP" --max-len "$MAXLEN" --upgrade-authority "$DEPLOYER" -k "$DEPLOYER" -u "$BASE_RPC" --use-rpc --max-sign-attempts 60 2>&1 | tee -a "$LOG"
R5_NET=devnet R5_ADMIN="$DEPLOYER" R5_AUTHORITY="$GA" R5_VALIDATOR="$VALIDATOR" R5_BASE_RPC="$BASE_RPC" R5_ER_RPC="$ER_RPC" \
  R5_SLOT_MS="$SLOT_MS" R5_TREASURY_LAMPORTS="$TREASURY_LAMPORTS" R5_ARENAS="$ARENAS" R5_PARTS=1 R5_LEAD=13 R5_STATE="$STATE" \
  node tools/arena-bridge/r5/setup.ts 2>&1 | tee -a "$LOG"
{ solana program show "$PID" -u "$BASE_RPC"; solana program show --buffers -k "$DEPLOYER" -u "$BASE_RPC"
  echo "# balances after: deployer $(bal "$DEPLOYER"), game-authority $(bal "$GA") lamports"; } 2>&1 | tee -a "$LOG"
echo "done: $LOG"
