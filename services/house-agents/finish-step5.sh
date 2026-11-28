#!/usr/bin/env bash
# Finish W5 Step 5 once the Anthropic account can be called again (it hit its Console usage limit on 2026-11-27).
#   bash finish-step5.sh <env file> <gateway url>
# 1. probe the API (stops here if it is still blocked); 2. delete the quality matches whose LLM arm fell back to
# scripted; 3. re-run them (quality-run.sh skips the clean ones); 4. LLM load: 3 concurrent all-LLM worlds, one with
# the narrated house caster; 5. print the analysis. Caps: the shared ledger's $15 (quality-run.sh), the breaker.
set -uo pipefail
ENVF="$1"; GW="$2"
cat > src/.probe.mts <<'P'
import Anthropic from "@anthropic-ai/sdk";
process.loadEnvFile(process.argv[2]!);
const c = new Anthropic({ apiKey: process.env["LLM_API_KEY_ANTHROPIC"], maxRetries: 0 });
try { await c.messages.create({ model: "claude-haiku-5-5", max_tokens: 8, messages: [{ role: "user", content: "ok" }] }); console.log("api ok"); }
catch (e) { console.log("api blocked:", (e as { status?: number }).status); process.exit(3); }
P
node_modules/.bin/tsx src/.probe.mts "$ENVF"; rc=$?; rm -f src/.probe.mts; [ $rc -eq 0 ] || exit $rc
python3 - <<'PY'
import json, glob, os
for f in glob.glob("runs/quality/*.json"):
    s = json.load(open(f))["summary"]
    llm = next(v for k, v in s["arms"].items() if k.endswith(":llm"))
    if llm["by_source"].get("llm", 0) < 0.99 * sum(llm["by_source"].values()):
        os.remove(f); print("re-run", os.path.basename(f))
PY
bash quality-run.sh "$ENVF" "$GW" 4
sed 's/^    tier: strong$/    tier: fast/' personas.yaml > runs/personas-quality.yaml
export ARENA_GATEWAY_URL="$GW" HOUSE_PERSONAS_FILE=runs/personas-quality.yaml HOUSE_DAILY_USD_CAP=15 HOUSE_MAX_LLM_CALLS=0 \
  HOUSE_MAX_MATCHES_PER_HOUR=0 HOUSE_DAILY_TOKEN_BUDGET=0 HOUSE_LOG=json HOUSE_STATE_DIR=runs
mkdir -p runs/load
for k in 1 2 3; do
  extra=(); [ $k -eq 1 ] && extra=(--caster llm --transcript runs/load/caster-narrated.jsonl)
  node_modules/.bin/tsx src/main.ts match --env "$ENVF" --rounds full --seed "$(printf '%064x' $((300+k)))" --brain llm ${extra[@]+"${extra[@]}"} --out runs/load/load-$k.json > /dev/null 2> runs/load/load-$k.log &
done
wait
python3 analyze-quality.py runs/quality
python3 - <<'PY'
import json, glob
ms = sorted(r["ms"] for f in glob.glob("runs/load/load-*.json") for r in json.load(open(f))["records"] if r["source"] == "llm")
q = lambda p: ms[min(len(ms) - 1, int(p * len(ms)))] if ms else None
print("load: llm decisions", len(ms), "p50", q(.5), "p95", q(.95), "max", ms[-1] if ms else None)
c = json.load(open("runs/load/load-1.json"))["summary"].get("caster")
print("caster:", c)
PY
