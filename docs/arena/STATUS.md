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
