# Arena status (one current file; update at every checkpoint)

**Updated:** 2026-11-29 (checkpoint 3) · **Plan:** [`19-REMAINING-PLAN.md`](19-REMAINING-PLAN.md), launch order
[`20-LAUNCH-PLAN.md`](20-LAUNCH-PLAN.md) · **Decisions:** [`decisions/FIN-DECISIONS.md`](decisions/FIN-DECISIONS.md) ·
**Health:** live on devnet at https://app.fallrush.fun (gateway, bridge, relay, phone lobby host on the shared VPS);
nothing pushed to GitHub. Older history: `git log -p -- docs/arena/STATUS.md` and the proof notes.

## Where each phase stands

| Phase | State | Evidence / next |
|---|---|---|
| **A** stabilise | **met** | `docs/proof/A7-merge.md` |
| **B** real R5 (local) | **met**: 7 full 12-agent matches, 1,320 gates equal, P0 0 | `docs/proof/A4-bridge.md` §11 |
| **C** agents, caster, skill | **met with an honest fail**: C2 skill + fresh-agent proof; C1 quality bar FAILS (LLM no edge over AUTO), injection 20/20 contained, caster 0 chain claims, load ok at 24 seats | `docs/proof/A5-*.md` |
| **D** spectator | **met**: 2D and 3D verified on live devnet matches; 3D in Byte's iframe; crash → `/2d/` | `A6-spectator.md` §7b; Final wide-shot framing fixed (83ee89d, deployed; recorded-stream tests 295/295 + 186/186) |
| **E** Ghost Duel | **partial**: merged, LiteSVM-tested, live build identical. On `fin/duel2` (a3fe034, not merged): dedicated pool PDA + FIN-08 split (forger gets half), 14 tests, real local MagicBlock base↔ER run PASS (28 checks), all identity gates pass; **size bar FAILS by 928 B** (1,450,936 B vs 1,450,008) | `A10-duels.md`; Akash: raise the bar to ≈1,451,000 B or ship without it; devnet upgrade needs ≈7.39 SOL on the deployer |
| **F** devnet | **met**: 5/5 gated matches, 901/901 gates, P0 0, markets PAID, drops, Crowns → vault, replay byte-exact | `A6-devnet.md` |
| **F3** hosting | **met** on devnet: world budget 1 live / 6 a day; arena 1 phones (on-demand host), arena 2 agents; relay gas tank; gateway HTTPS client deployed (22ce5dd) | `A12-hosting.md` |
| **G** mobile | **partial**: release APK on the site, device wallet, emulator full match via the lobby host; wallet app (Seed Vault / MWA) is the default, device wallet the fallback (APK 2948f0ef…, emulator only) | real phone (M-8) and a devnet phone match pending |
| **H** Byte | **partial**: 2 entries in review (`gp_sru3xjwh895s`, `gp_bpzdbg8ajoah`); private run (3D in the iframe, ended by a Byte restart) | `docs/arena/byte/SUBMITTED.md` |
| **I** QA + submission | **partial**: devnet numbers filled (doc 16 §6, PROOF, README); load + chaos on devnet not run (SOL) | videos, submit |

## Devnet balances (29 Nov)
Game authority ≈ 0.145 SOL (≈ 0.011–0.015 per match, shared by phone and agent matches); deployer 0.008; decide payer
0.42; crank payer 0.10; relay gas 0.15; treasury ≈ 0.058. A program upgrade (Duel) needs ≈ 10 SOL temporarily in a
buffer (refunded on close).

## Open findings
- Phone input share 78–81 % on the emulator (bar 95 %); real phone not measured.
- Byte: run ended by Byte's server restart; T3 (broadcast) and T4 (10 min unattended) still to do.
- Gateway: public `/v1/act` has no `beat` field (late acts guarded client-side only).

## Waiting on Akash
- Devnet SOL: ≈ 2 SOL to the game authority `4d3oNJDNuQRojMcL8EtRJ3nJxx9vkULn6PTi91pkfQSS`; ≈ 10 SOL to the deployer
  `31NgH49nPC6JV6Gu3CWRzwZBptQM6eUA2SfMxiWAGY4o` only if the Duel upgrade should go to devnet.
- Duel size bar (FIN-08): raise to ≈1,451,000 B, or ship the Duel later as an upgrade.
- FIN-01 (house claim key) and FIN-02 (W6 identity rule for Arena-only C# edits).
- Phone test (M-8) from https://app.fallrush.fun/download; M3 needs the RUSH mint key copied.
- Backups of `~/.config/fall-rush/android/` and `~/.config/fall-rush/arena-devnet/`; Cloudflare SSL Full (strict);
  rotate the Helius key; film, push, submit.

## Fallbacks triggered (doc 14 §4)
- none (Phase E gate 0 failure handled inside FIN-03 by FIN-04; D-C stays the fallback)

## W5 house agents + W7 house caster (branch `arena-w5`, 2026-11-27 23:xx IST)
- **Done:** Step 0 drift check (D1–D10, `docs/proof/A5-house-agents.md` §1); Step 1 runner + scripted brain; Step 2
  LLM brain (live smoke 48 calls ≈ $0.03: Haiku 5.5 p50 2.07 s / p95 2.6 s, Sonnet 5.5 p50 2.6 s / p95 3.9 s, caching
  on, 0 invalid); Step 3 house caster (rules + narration); Step 4 caps / metrics / Dockerfile; red team + independent
  review, all accepted findings fixed; 45 tests. Decisions W5-01…07 in `docs/arena/decisions/W5-DECISIONS.md`.
- **Measured:** scripted vs AUTO in-match A/B over 40 matches = no edge (0.525 share).
- **Waiting on Akash:** the LLM budget (cost table A5 §5) before the 20/40-match quality run, the narrated caster
  match, the live 20-trial injection test and the LLM load test; Claude-only vs a second provider; the quality-bar
  change (W5-07); the system-prompt size on the current tokenizer (D6).
- **Requests out:** R-1…R-7 (W5-DECISIONS.md) to Track C / core.
- **Update 2026-11-28 00:2x IST:** quality run cut short by the Anthropic account's own usage limit (17:52Z,
  "regain access 2026-12-01 00:00 UTC"): 12 clean matches; bars met where measurable (AUTO 0 %, p95 2.15 s, early-out
  0/60, injection 0/20); LLM-vs-AUTO not settled. Circuit breaker + uncharged 4xx added. `serve` mode verified end to
  end. **Blocked on Akash:** raise the Console usage limit, then `bash services/house-agents/finish-step5.sh` (≈ $3–4).
- **Update 2026-11-28 01:4x IST — real chain:** house agents now play on the real local chain (`services/house-agents/realchain/`:
  R5's localnet program build f746af6 + mb-stack + VRF + W4 bridge with the W3c shim + gateway ARENA_CHAIN=bridge, real
  LLM, real persona tiers). First real-chain match: 15.4 min, 0 P0, 556 LLM decisions, 16 late acts (2.9 %). Running in
  the background: `ab-series.sh 10` (LLM vs AUTO, 4 matches per batch, heavy-lock per batch, $15/day cap → pauses until
  the UTC day rolls), then the all-LLM batch with the narrated house caster. Results: `runs/realchain/*/m*.json`,
  `python3 analyze-quality.py <dir>`.
- **Update 2026-11-28 04:2x IST — W5 requests implemented** (asked by Akash): gateway branch **`w5/gateway-requests`**
  (worktree `~/Downloads/w5-gw-req`, commit `1993751`, off `cp/c-gateway` 442c147, **not merged**: Track C to review):
  R-2 SSE ids + `Last-Event-ID` resume + `phase: round` events; R-3/R-4/R-5 a service-token house-caster route
  (frames `by: HOUSE`, yields to a Byte caster active in the last 60 s) and a narration `line` on caster acts (public
  and internal), published in the `caster` frame; 65 gateway tests, clippy clean. House agents use them when present
  (fallback to the public caster role on older gateways); E2E on the branch build: 9/9 narration lines on stream.
  R-8 withdrawn (a W5 runner bug: catch-up acted for alive-but-not-live seats; fixed). R-9 root-caused: the local
  chain lacks the ephemeral SPL token program's rent pool → the post-match top-up blocked the next create; funded in
  W5's launcher; R5's `a4-r5.sh` needs the same line. Open (not W5 code): R-1 plan intent, R-6 contact event, R-7 odds.
  Honest-claims fix: the house caster never says "verified on Solana" on the mock or a local validator.
- **Stopped 2026-11-28 05:3x IST (Akash):** (A5 §14) real-chain LLM-vs-AUTO A/B, 16 matches: LLM share 0.527 (0.543 on the 14
  without the API-outage batch), p ≈ 0.6 — a tie, not a demonstrated win; AUTO in LLM seats 0.29 % when the API is
  healthy; p95 2.86 s; early-out 0/16; 0 alerts. All runs stopped, the local stack torn down, the heavy lock free.
  Resume: `realchain/ab-series.sh <n>`. Gateway requests on `w5/gateway-requests` (1993751) await Track C.
