#!/usr/bin/env bash
# The LLM-vs-AUTO quality series on the real (local) chain: <batches> batches of 2 matches in parallel (one per pool
# arena: an arena is released only when the bridge restarts after the match, so a stack serves 2 matches), arms
# swapped within each batch, each batch its own heavy-lock + stack (see w5-local.sh). Stops before a batch when today's spend
# ledger (UTC) is at >= $14 of the $15/day cap, and waits for the next UTC day.
#   bash realchain/ab-series.sh <batches>
set -uo pipefail
cd "$(dirname "$0")/.."
N="${1:-10}"
spent() { python3 -c "
import json,datetime; d=datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%d')
print(sum(json.loads(l).get('usd',0) for l in open('runs/spend-ledger.jsonl') if json.loads(l).get('day')==d))" 2>/dev/null || echo 0; }
for b in $(seq 1 "$N"); do
  while python3 -c "import sys; sys.exit(0 if float('$(spent)') >= 14 else 1)"; do
    echo "batch $b: today's spend $(spent) >= \$14, waiting for the UTC day to roll ($(date -u +%T)Z)"; sleep 600
  done
  echo "batch $b start $(date +%T), spend today \$$(spent)"
  bash realchain/w5-local.sh "ab2x$b" 2 "--ab llm,auto" "--ab llm,auto --swap"
  echo "batch $b end $(date +%T) rc=$?"
done
echo "series done"
