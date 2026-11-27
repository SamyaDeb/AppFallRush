#!/usr/bin/env python3
"""W5 quality-run analysis (W5-07): per comparison, the LLM arm's share of the rounds survived in each match (the
ladder fixes the total), a two-sided sign test over matches, champions, the AUTO rate of the LLM seats, decision
latency, and the early-elimination bar. Usage: python3 analyze-quality.py runs/quality"""
import glob, json, math, sys, collections, statistics

d = sys.argv[1] if len(sys.argv) > 1 else "runs/quality"
groups = collections.defaultdict(list)
lat = collections.defaultdict(list)
for f in sorted(glob.glob(f"{d}/*.json")):
    j = json.load(open(f))
    s = j["summary"]
    if not s.get("arms"):
        # an all-LLM match (no arms): the whole house is one "llm" arm, share 1.0, kept for AUTO rate / latency / bars
        s["arms"] = {"A:llm": {"share": 1.0, "champion": any(x["champion"] for x in s["seats"]), "by_source": s["by_source"]}}
    comp = "-vs-".join(k.split(":")[1] for k in sorted(s["arms"]))
    groups[comp].append((f, s))
    for r in j["records"]:
        lat[r["source"]].append(r["ms"])

def sign_p(k, n):
    # two-sided exact binomial(0.5) p for k successes of n
    if n == 0:
        return 1.0
    tail = sum(math.comb(n, i) for i in range(0, min(k, n - k) + 1)) / 2 ** n
    return min(1.0, 2 * tail)

out = {}
for comp, ms in groups.items():
    shares, wins, ties, champs, voided = [], 0, 0, 0, 0
    src = collections.Counter()
    early = 0
    for f, s in ms:
        llm = next(v for k, v in s["arms"].items() if k.endswith(":llm"))
        if llm["by_source"].get("resting"):
            voided += 1
            continue
        shares.append(llm["share"])
        wins += llm["share"] > 0.5
        ties += llm["share"] == 0.5
        champs += llm["champion"]
        src.update(llm["by_source"])
        early += bool(s.get("early_out"))
    n = len(shares)
    dec = sum(src.values()) or 1
    out[comp] = {
        "matches": n,
        "voided_resting": voided,
        "llm_share_mean": round(statistics.mean(shares), 3) if shares else None,
        "llm_share_median": round(statistics.median(shares), 3) if shares else None,
        "llm_share_gt_half": wins,
        "ties": ties,
        "sign_test_p": round(sign_p(wins, n - ties), 3),
        "llm_champions": f"{champs}/{n} (even = {n/2:.0f})",
        "llm_seat_sources": dict(src),
        "llm_seat_auto_rate": round(src.get("auto", 0) / dec, 4),
        "matches_with_round1_out_lt_15s": early,
    }

def q(a, p):
    a = sorted(a)
    return a[min(len(a) - 1, max(0, math.ceil(p * len(a)) - 1))] if a else None

out["latency_ms"] = {k: {"n": len(v), "p50": q(v, .5), "p95": q(v, .95), "max": max(v) if v else None} for k, v in lat.items()}
print(json.dumps(out, indent=1))
