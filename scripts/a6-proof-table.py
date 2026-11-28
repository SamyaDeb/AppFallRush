#!/usr/bin/env python3
"""A6 devnet PROOF table from run dirs (scripts/a6-devnet-matches.sh output). Prints Markdown: one summary row per match
and one evidence block (devnet explorer links: Solana devnet for base-layer accounts / tx, devnet-as for rollup tx).
  python3 scripts/a6-proof-table.py docs/proof/a6/devnet/<run>... [--replay replay.txt]"""
import json, re, sys, os
from urllib.parse import quote

ER = quote("https://devnet-as.magicblock.app", safe="")
def base_tx(s): return f"[`{s[:8]}…`](https://explorer.solana.com/tx/{s}?cluster=devnet)"
def er_tx(s): return f"[`{s[:8]}…`](https://explorer.solana.com/tx/{s}?cluster=custom&customUrl={ER})"
def acct(a): return f"[`{a[:6]}…{a[-4:]}`](https://explorer.solana.com/address/{a}?cluster=devnet)"
BASE_WHAT = {"create_match", "delegate_match"}  # sent on Solana devnet; everything else of the lifecycle on the rollup

av = sys.argv[1:]
args = [a for i, a in enumerate(av) if not a.startswith("--") and not (i > 0 and av[i - 1] == "--replay")]
replay = {}
if "--replay" in sys.argv:
    for l in open(sys.argv[sys.argv.index("--replay") + 1]):
        m = re.match(r"(\S+)/(m\d+)-replay\.json: (.*)", l.strip())
        if m: replay[(os.path.basename(m.group(1)), m.group(2))] = m.group(3)
rows, blocks = [], []
for d in args:
    run = os.path.basename(d.rstrip("/"))
    spent = json.load(open(f"{d}/sol-spent.json"))
    txs = [json.loads(l) for l in open(f"{d}/bridge.log") if l.startswith('{"t"') and '"ev":"tx"' in l]
    for f in sorted(os.listdir(d)):
        if not re.fullmatch(r"m\d+\.json", f): continue
        x = json.load(open(f"{d}/{f}")); mi = f[:-5]
        p, s, e = x["preview"], x.get("settle") or {}, x["econ"]
        mk = [m for m in e.get("markets", []) if m["match"]]
        cg = s.get("crownGate", {})
        rp = replay.get((run, mi), "not run")
        rp_ok = rp.startswith("replay = chain")
        rows.append(f"| `{run}` {mi} | {x['outcome']} / {x.get('chainStatus')} | {x.get('champion')} (HOUSE) | {x['beats']} ({x['decisionBeats']}) | "
                    f"{p['equal']}/{p['compared']} of {p['replayBeats']}, verify {p['verifyOk']}/{p['verifyFrames']}, missing {len(p['missingChain'])} | {x['p0']['total']} | "
                    f"{'yes' if rp_ok else rp[:40]} | {sum(1 for m in mk if m['status'] >= 2)}/5 (status {','.join(str(m['status']) for m in mk)}) | "
                    f"{'1 (beat %d)' % e['drop']['beat'] if e.get('drop') else 0} | {'ok' if cg.get('ok') else cg.get('why')} | {x['wallS']:.0f} | {spent['total_sol']:.6f} |")
        m = x["matchPda"]
        mine = [t for t in txs if t.get("m") == m]
        life = "; ".join(f"{t['what']} {base_tx(t['sig']) if t['what'] in BASE_WHAT else er_tx(t['sig'])}" for t in mine if t.get("sig"))
        smp = x["tx"].get("sample", {})
        crown = s.get("receipt", {}).get("crown")
        b = [f"**{run} {mi}** — world `{x['world']}`, Match {acct(m)} (arena {x['arenaId']}), wall {x['wallS']:.0f} s, beat p50 / p95 {x['beatMs']['p50']} / {x['beatMs']['p95']} ms",
             f"- lifecycle (bridge): {life}",
             f"- per beat (rollup): commit {', '.join(er_tx(t) for t in smp.get('commit', [])) or '—'} · reveal {', '.join(er_tx(t) for t in smp.get('reveal', [])) or '—'} · advance {', '.join(er_tx(t) for t in smp.get('advance', [])) or '—'} "
             f"({x['tx']['commitTxs']} commit / {x['tx']['revealTxs']} reveal / {x['tx']['advanceTxs']} advance tx; {x['bridge']['cranks'] if x.get('bridge') else '?'} cranks, crank CU max {x['crankCu'].get('max')})",
             f"- Chaos Drop: {er_tx(e['drop']['tx']) if e.get('drop') else '—'}{' (wind gust, beat %d, in the replay from beat %d)' % (e['drop']['beat'], e['dropsInReplay'][0]['beat']) if e.get('drop') and e.get('dropsInReplay') else ''}; bet: {er_tx(e['bet']['tx']) if e.get('bet') else 'none (' + json.dumps(e.get('lastBetErr')) + ')'}",
             f"- Crown asset {acct(crown) if crown else '—'}, owner {acct(cg['crownOwner']) if cg.get('crownOwner') else '—'} = ArenaVault PDA {acct(cg['vaultPda']) if cg.get('vaultPda') else '—'}: {cg.get('ok')}; receipt flags {s.get('receipt', {}).get('flags')}, xflags {s.get('receipt', {}).get('xflags')} (VAULT); claim key `{x.get('houseClaim')}`",
             f"- SOL spent (balances before → after): " + ", ".join(f"{k} {v:.6f}" for k, v in spent.items() if k != "total_sol") + f"; total {spent['total_sol']:.6f}",
             f"- replay: {rp}"]
        blocks.append("\n".join(b))
print("| Run / match | Outcome / chain | Champion | Beats (decision) | Gates equal (display = chain) | P0 | Replay byte-exact | Markets settled | Chaos Drops | Crown → vault | Wall s | SOL spent |")
print("|---|---|---|---|---|---|---|---|---|---|---|---|")
print("\n".join(rows)); print(); print("\n\n".join(blocks))
