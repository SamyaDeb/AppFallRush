#!/usr/bin/env bash
# W5 quality run (Step 5), approved by Akash 2026-11-27: in-match A/B on the mock chain, Haiku in every LLM seat,
# a $15 cap on the shared spend ledger. usage: bash quality-run.sh <env file> <gateway url> [parallel=4]
set -uo pipefail
ENVF="$1"; GW="$2"; P="${3:-4}"
OUT=runs/quality; mkdir -p "$OUT"
sed 's/^    tier: strong$/    tier: fast/' personas.yaml > runs/personas-quality.yaml
export ARENA_GATEWAY_URL="$GW" HOUSE_PERSONAS_FILE=runs/personas-quality.yaml HOUSE_DAILY_USD_CAP=15 HOUSE_MAX_LLM_CALLS=0 \
  HOUSE_MAX_MATCHES_PER_HOUR=0 HOUSE_DAILY_TOKEN_BUDGET=0 HOUSE_LOG=json HOUSE_STATE_DIR=runs
JOBS=()
for i in $(seq 100 119); do for sw in "" "--swap"; do JOBS+=("llm,auto $i $sw"); done; done
for i in $(seq 200 209); do for sw in "" "--swap"; do JOBS+=("llm,scripted $i $sw"); done; done
one() {
  local arms=$1 i=$2 sw=${3:-} seed tag
  seed=$(printf "%064x" "$i"); tag="${arms/,/-vs-}-$i${sw:+-swap}"
  [ -f "$OUT/$tag.json" ] && return 0
  node_modules/.bin/tsx src/main.ts match --env "$ENVF" --rounds full --seed "$seed" --ab "$arms" $sw --out "$OUT/$tag.json" > /dev/null 2> "$OUT/$tag.log"
  echo "done $tag $(date +%T)"
}
for j in "${JOBS[@]}"; do
  while [ "$(jobs -rp | wc -l)" -ge "$P" ]; do sleep 1; done
  one $j &
done
wait
