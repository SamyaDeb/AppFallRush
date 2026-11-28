#!/usr/bin/env bash
# A6 devnet, Phase F step 4: gated 12-agent matches on Solana devnet + devnet-as against the VPS stack (A12: the
# arena-gateway / arena-bridge containers on app.fallrush.fun's box, ARENA_CHAIN=bridge, ARENA_NET=devnet). One match per
# invocation by default, run from the Mac:
#   an SSH tunnel to the gateway (127.0.0.1:8790) and the bridge (127.0.0.1:8791) on the box → the role balances (stop
#   below the need) → tools/arena-bridge/r5/driver.ts with R5_REMOTE=1 (house seats through the gateway's internal API,
#   every gate's chain World read from devnet-as, markets + a bet + a Chaos Drop by the devnet buyer, Crown → ArenaVault
#   checked) → balances after → secrets scan → SHA256SUMS, in docs/proof/a6/devnet/<UTC>-<label>-<commit>/.
#
#   bash scripts/a6-devnet-matches.sh [--matches 1] [--seed 1] [--label m1] [--rounds full|final_only]
#
# Inputs (paths only; nothing secret is printed or written to the run dir):
#   ~/.config/fall-rush/vps.env (VPS_IP, SSH_KEY) · ~/.config/fall-rush/arena-devnet/rpc.env (HELIUS_DEVNET_RPC, base RPC
#   for the driver's reads) · ~/.config/fall-rush/arena-devnet/vps/gateway.env (ARENA_SERVICE_TOKEN of the VPS gateway,
#   0600) · ~/.config/fall-rush/arena-devnet/{game-authority,bridge-decide-payer,bridge-crank-payer}.json (public keys
#   only, for balances; the driver loads the game authority read-only for nothing but the stand-in, which is off) ·
#   ~/.local/state/fall-rush/arena-devnet/{setup.json,keys/buyer.json} (r5/setup.ts devnet + r5/buyer-devnet.ts).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MATCHES=1 SEED=1 LABEL="" ROUNDS=full
while [ $# -gt 0 ]; do
  case "$1" in
    --matches) MATCHES="$2"; shift 2;; --seed) SEED="$2"; shift 2;; --label) LABEL="$2"; shift 2;; --rounds) ROUNDS="$2"; shift 2;;
    *) echo "unknown option $1"; exit 2;;
  esac
done
DIRTY="$(git -C "$ROOT" status --porcelain --untracked-files=no -- tools scripts services crates)"
[ -z "$DIRTY" ] || { echo "refused: commit the harness first:"; echo "$DIRTY"; exit 1; }
COMMIT="$(git -C "$ROOT" rev-parse HEAD)"
CFG="$HOME/.config/fall-rush/arena-devnet"; STATE="$HOME/.local/state/fall-rush/arena-devnet"
set -a; . "$HOME/.config/fall-rush/vps.env"; . "$CFG/rpc.env"; set +a
: "${VPS_IP:?}" "${SSH_KEY:?}" "${HELIUS_DEVNET_RPC:?}"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
RUN="$ROOT/docs/proof/a6/devnet/$STAMP-${LABEL:-m$MATCHES}-${COMMIT:0:7}"
mkdir -p "$RUN"
# one multiplexed SSH connection for the tunnel, the log tails and the checks (the box drops bursts of new connections)
CM="$HOME/.ssh/cm-arena-a6-%C"
SSHO=(-o BatchMode=yes -o ConnectTimeout=30 -o ServerAliveInterval=15 -o ControlMaster=no -o "ControlPath=$CM" -i "$SSH_KEY")
GWP=${A6_GW_PORT:-28790} BRP=${A6_BR_PORT:-28791}
for p in $GWP $BRP; do if lsof -nP -iTCP:$p -sTCP:LISTEN >/dev/null 2>&1; then echo "local port $p is taken: set A6_GW_PORT / A6_BR_PORT"; exit 3; fi; done
CLAIM_PUB="$(tr -d '[:space:]' < "$CFG/house-claim.pub")"

rpc() { curl -s -m 20 -X POST -H 'content-type: application/json' --data "$1" "$HELIUS_DEVNET_RPC"; }
lamports() { local v t; for t in 1 2 3 4 5 6; do
  v=$(rpc "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getBalance\",\"params\":[\"$1\",{\"commitment\":\"confirmed\"}]}" | python3 -c 'import json,sys;print(json.load(sys.stdin)["result"]["value"])' 2>/dev/null) && [ -n "$v" ] && { echo "$v"; return; }
  sleep 3; done; echo "getBalance failed for $1" >&2; return 1; }
TREASURY=$(cd "$ROOT/tools/arena-bridge" && node --no-warnings -e 'import("./r5/lib.ts").then(m=>console.log(m.X.treasury().toBase58()))')
BUYER=$(solana-keygen pubkey "$STATE/keys/buyer.json")
GA="$(solana-keygen pubkey "$CFG/game-authority.json")" DP="$(solana-keygen pubkey "$CFG/bridge-decide-payer.json")" CP="$(solana-keygen pubkey "$CFG/bridge-crank-payer.json")"
# role:pubkey:need (lamports) for one more match (A6 plan §4 per match + margin; the bridge itself skips a DropQueue
# top-up that would leave the decide payer < 0.5 SOL). bash 3.2: no associative arrays.
ROLES="game_authority:$GA:40000000 decide_payer:$DP:500000000 crank_payer:$CP:10000000 treasury:$TREASURY:10000000 buyer:$BUYER:5000000 house_claim:$CLAIM_PUB:0"
balances() { local out="{" r; for r in $ROLES; do IFS=: read -r k p _ <<< "$r"; out+="\"$k\":{\"pubkey\":\"$p\",\"lamports\":$(lamports "$p")},"; done; echo "${out%,}}"; }
BEFORE="$(balances)"; echo "$BEFORE" > "$RUN/balances-before.json"
for r in $ROLES; do
  IFS=: read -r k _ need <<< "$r"
  have=$(python3 -c "import json,sys;print(json.loads(sys.argv[1])[sys.argv[2]]['lamports'])" "$BEFORE" "$k")
  if [ "$have" -lt "$need" ]; then echo "STOP: $k holds $have lamports < need $need (report; no airdrop, no purchase)"; exit 4; fi
done

# the tunnel (closed on exit)
# the master connection (retried: the box drops bursts of new connections), then the forwards on it
for t in 1 2 3 4 5 6; do
  ssh -o BatchMode=yes -o ConnectTimeout=30 -o ServerAliveInterval=10 -o ServerAliveCountMax=6 -o ControlMaster=yes -o "ControlPath=$CM" -o ControlPersist=yes -i "$SSH_KEY" -fN "root@$VPS_IP" < /dev/null 2>/dev/null && break
  echo "ssh attempt $t failed; retry in 20 s"; sleep 20
done
ssh "${SSHO[@]}" -O forward -L "127.0.0.1:$GWP:127.0.0.1:8790" -L "127.0.0.1:$BRP:127.0.0.1:8791" "root@$VPS_IP"
# watchdog (devnet m6: the master dropped mid-match and the driver's seats fell back to AUTO): every 10 s, if the
# gateway is unreachable through the forward, re-open the master and the forwards; each re-open is logged in the run dir
(
  while sleep 10; do
    curl -s -m 4 -o /dev/null "http://127.0.0.1:$GWP/healthz" && continue
    echo "$(date -u +%FT%TZ) tunnel down: re-opening" >> "$RUN/tunnel.log"
    ssh -o "ControlPath=$CM" -O exit "root@$VPS_IP" 2>/dev/null
    ssh -o BatchMode=yes -o ConnectTimeout=20 -o ServerAliveInterval=10 -o ServerAliveCountMax=6 -o ControlMaster=yes -o "ControlPath=$CM" -o ControlPersist=yes -i "$SSH_KEY" -fN "root@$VPS_IP" < /dev/null 2>/dev/null \
      && ssh "${SSHO[@]}" -O forward -L "127.0.0.1:$GWP:127.0.0.1:8790" -L "127.0.0.1:$BRP:127.0.0.1:8791" "root@$VPS_IP" 2>/dev/null \
      && echo "$(date -u +%FT%TZ) tunnel re-opened" >> "$RUN/tunnel.log"
  done
) &
WD=$!
trap 'kill $WD 2>/dev/null; ssh -o "ControlPath=$CM" -O exit "root@$VPS_IP" 2>/dev/null || true' EXIT
for _ in $(seq 1 30); do curl -s -m 2 "http://127.0.0.1:$GWP/healthz" >/dev/null && break; sleep 1; done
HEALTH="$(curl -s -m 5 "http://127.0.0.1:$GWP/healthz" || true)"
echo "gateway (VPS): $HEALTH"
case "$HEALTH" in *'"chain":"bridge"'*) ;; *) echo "the VPS gateway is not on ARENA_CHAIN=bridge"; exit 3;; esac
TAG="$(ssh "${SSHO[@]}" "root@$VPS_IP" "grep '^ARENA_TAG=' /opt/arena/compose.env | cut -d= -f2" < /dev/null)"
SO_SHA="$(grep '^so_sha256=' "$CFG/a6-approved.txt" | cut -d= -f2)"
python3 - "$RUN/run.json" "$HEALTH" <<PY
import json,sys
json.dump({"commit":"$COMMIT","started":"$STAMP","net":"devnet","stack":"VPS app.fallrush.fun (A12) images :$TAG, ARENA_CHAIN=bridge, bridge ARENA_NET=devnet","program":"7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4","so_sha256":"$SO_SHA","er":"https://devnet-as.magicblock.app","validator":"MAS1Dt9qreoRMQ14YQuhg8UTZMMzDdKhmkZMECCzk57","base":"Solana devnet (Helius RPC; key not recorded)","arenas":[1,2],"args":{"matches":$MATCHES,"seed":$SEED,"rounds":"$ROUNDS","econ":"bridge","pace":"1","kill":"none"},"houseClaimPubkey":"$CLAIM_PUB","gatewayHealth":json.loads(sys.argv[2]),"host":{"node":"$(node -v)"}},open(sys.argv[1],"w"),indent=1)
PY

set +e
( cd "$ROOT/tools/arena-bridge" && R5_REMOTE=1 R5_RUN_DIR="$RUN" R5_STATE="$STATE" R5_ENV_DIR="$CFG/vps" \
  R5_AUTHORITY="$CFG/game-authority.json" R5_NET=devnet R5_BASE_RPC="$HELIUS_DEVNET_RPC" R5_ER_RPC=https://devnet-as.magicblock.app \
  R5_VALIDATOR=MAS1Dt9qreoRMQ14YQuhg8UTZMMzDdKhmkZMECCzk57 R5_ARENAS=1,2 R5_GATEWAY_PORT=$GWP R5_BRIDGE_PORT=$BRP \
  R5_MATCHES="$MATCHES" R5_PARALLEL=1 R5_ROUNDS="$ROUNDS" R5_SEED="$SEED" R5_ECON=bridge R5_PACE=1 R5_KILL=none \
  R5_HOUSE_CLAIM_PUBKEY="$CLAIM_PUB" R5_MATCH_TIMEOUT_MS="${R5_MATCH_TIMEOUT_MS:-5400000}" \
  R5_SSH_KEY="$SSH_KEY" R5_SSH_HOST="root@$VPS_IP" R5_SSH_CONTROL="$CM" node --no-warnings r5/driver.ts ) 2>&1 | sed -E 's/api-key=[^&" ]+/api-key=<redacted>/g' | tee "$RUN/driver.out"
CODE=${PIPESTATUS[0]}
set -e
sleep 20 # the undelegation / Crown settle on Solana
AFTER="$(balances)"; echo "$AFTER" > "$RUN/balances-after.json"
python3 - "$RUN" <<'PY'
import json,sys
d=sys.argv[1]; b=json.load(open(d+"/balances-before.json")); a=json.load(open(d+"/balances-after.json"))
spent={k:(b[k]["lamports"]-a[k]["lamports"])/1e9 for k in b}
spent["total_sol"]=round(sum(v for v in spent.values()),9)
json.dump(spent,open(d+"/sol-spent.json","w"),indent=1); print("SOL spent:", json.dumps(spent))
PY
python3 - "$RUN/run.json" "$CODE" <<'PY'
import json,sys,datetime
r=json.load(open(sys.argv[1])); r["ended"]=datetime.datetime.utcnow().strftime("%Y%m%dT%H%M%SZ"); r["driverExit"]=int(sys.argv[2]); json.dump(r,open(sys.argv[1],"w"),indent=1)
PY
# secrets scan: the Helius key, the service token, the seat master, any keypair-shaped array
(
  umask 077; PAT="$(mktemp)"; trap 'rm -f "$PAT"' EXIT
  { printf '%s\n' "$HELIUS_DEVNET_RPC" | sed -nE 's/.*api-key=([^&]+).*/\1/p'; grep '^ARENA_SERVICE_TOKEN=' "$CFG/vps/gateway.env" | cut -d= -f2; grep '^ARENA_SEAT_MASTER=' "$CFG/seat-master.env" | cut -d= -f2; } | grep -v '^$' > "$PAT"
  if grep -rlF -f "$PAT" "$RUN" >/dev/null 2>&1 || grep -rliE 'api-key=[^<]' "$RUN" >/dev/null 2>&1 || grep -rlE '\[([0-9]{1,3},){63}[0-9]{1,3}\]' "$RUN" >/dev/null 2>&1; then
    echo "SECRETS SCAN FAILED: a secret value is in $RUN (not committing)"; exit 5
  fi
  echo "secrets scan: clean"
)
( cd "$RUN" && find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 shasum -a 256 > SHA256SUMS )
echo "run dir: ${RUN#$ROOT/} (driver exit $CODE)"
exit "$CODE"
