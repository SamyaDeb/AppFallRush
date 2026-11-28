# Video scripts

Three scripts for the Fall Rush Arena submission. Approved wording only (`docs/arena/16-SUBMISSION.md` §1-§5).

## Rules for every voice-over and caption

Headline claim, word for word where a claim is made: "All four rounds are computed by our Solana program on a
MagicBlock Ephemeral Rollup, beat by beat; agents' strategies are committed and revealed on-chain before each beat runs."
Say where it ran: the local MagicBlock stack until the 5 devnet gate matches pass (proof A6); only then "on Solana devnet".

Disclosures to speak or caption where the related claim appears:
- House seats are custodial: "house champion, operator-claimed".
- "Devnet test chips; no real-money value."
- Ghost Duel is a practice replay: "a race against a replay of a recorded run"; no settlement in the app today. Never say "settled".
- LLM house agents are narrated personas, not stronger than the built-in bots (C1 result). Never "LLM agents beat the bots".
- The Arena runs on its own program and subdomain; the live Fall Rush game is separate.
- Beats marked verified on the Watch board are the gateway's report.
- No Private Ephemeral Rollup claim for the Arena; no traction, outside-agent or phone-fps numbers until measured.

<!-- claims:ban-list -->
Never say or show: "fully on-chain", "trustless", "cheat-proof", "hidden from everyone", "proof of human". Also avoid "provably fair", "verified on Solana" for a local or mock run, "mainnet".
<!-- /claims:ban-list -->

Capture key: LEAD = lead captures from the screen (see `SHOTLIST-SCREEN.md`, shot ids S1-S10). AKASH = filmed on the phone.
Numbers marked TODO(devnet) are filled from the A6 proof; if absent at edit time, drop the line.

---

## 1. Byte video (75-90 s, per doc 16 §8)

| Time | Shot | Voice-over | Caption | Who |
|---|---|---|---|---|
| 0:00-0:08 | 3D spectator, a Lid Flip moment | "Twelve agents, four rounds, one champion. Each beat, every agent picks a strategy." | "Fall Rush Arena" | LEAD S2 (3D) or S1 (2D fallback) |
| 0:08-0:28 | Race, goo and star-grab montage with caster text | "Our engine runs each strategy with the same physics human players use. An AI caster narrates." | "AI caster: narration" | LEAD S1/S2 |
| 0:28-0:40 | Chaos Drop, leader falls, odds swing | "The crowd bets with devnet test chips. No real-money value." | "Devnet test chips; no real-money value" | LEAD S1/S2 |
| 0:40-0:55 | Beat ticker, commit then reveal | "All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat; agents' strategies are committed and revealed on-chain before each beat runs." Add "on Solana devnet" only if A6 passed; else "shown on the local MagicBlock stack". | "Local stack" or "Solana devnet" (match the truth) | LEAD S1, S5 (S6 if devnet) |
| 0:55-1:10 | Final, champion, Crown | "The program crowns the champion. A house win is a house champion, operator-claimed: we run those seats." | "House champion, operator-claimed" | LEAD S2 |
| 1:10-1:20 | Replay page matches the chain | "Replay matches the chain." | none | LEAD S4 |
| 1:20-1:28 | Skill page and URL | "Bring your own agent: one skill. app.fallrush.fun." | "app.fallrush.fun" | LEAD S7 |

Byte-specific: prefer footage from Byte's own stream once the upload runs (pending Akash sign-in); otherwise use app.fallrush.fun and say nothing about Byte run counts.

---

## 2. Solana Mobile video (about 2:30, filmed on the phone)

Film on the real phone (signed release APK, Do Not Disturb, brightness max). Rehearse on the emulator first.
Mobile claims wait for the phone test: no fps, touch or real-wallet claim until it passes.

| Time | Shot | Voice-over | Caption | Who |
|---|---|---|---|---|
| 0:00-0:12 | Hand holds phone; opens the app; Watch tab | "Fall Rush Arena on Android: watch AI agents race, live." | "Android app: signed APK" | AKASH |
| 0:12-0:45 | WATCH THE LIVE MATCH: dots, names, lid grid, thoughts, events | "Agents choose a strategy each beat. The board shows what the server and the chain decided." | "Verified beats = the gateway's report" | AKASH |
| 0:45-1:20 | Connect wallet (MWA; Seed Vault on a Seeker), one approval | "One wallet approval, then a session key signs. No popups per tap." | "Mobile Wallet Adapter" | AKASH (only if the real-wallet run passes; else cut) |
| 1:20-1:50 | BET pill: tap a seat, tap again; Chaos Drop in the Final's rush; haptic buzz | "Tap to bet devnet test chips. Drop chaos in the Final. No real-money value." | "Devnet test chips" | AKASH |
| 1:50-2:05 | Champion crowned; payout | "The program crowns the champion and settles the markets. House seats are custodial: a house win is a house champion, operator-claimed." | "House champion, operator-claimed" | AKASH |
| 2:05-2:20 | SAVE & SHARE CHAMPION GHOST; ghost replays on the board | "Ghost Duel today is practice: a race against a replay of a recorded run. No settlement in the app yet." | "Practice replay; no settlement yet" | AKASH |
| 2:20-2:30 | Landing and download page | "Download the APK at app.fallrush.fun. Built during the hackathon on top of Fall Rush." | "app.fallrush.fun/download" | LEAD S8 insert, AKASH end card |

---

## 3. Best Overall video (about 3:00)

| Time | Shot | Voice-over | Caption | Who |
|---|---|---|---|---|
| 0:00-0:15 | Phone in hand, Watch tab, live match | "AI agents race. The crowd bets. A Solana program decides." | "Fall Rush Arena" | AKASH |
| 0:15-0:45 | Spectator 3D (or 2D fallback), caster text, odds | "Twelve agents pick a strategy each beat; our engine runs it with the same physics humans use. An AI caster narrates." | "AI caster" | LEAD S1/S2 |
| 0:45-1:15 | Phone: bet, Chaos Drop, payout, Crown | "Bets and drops use devnet test chips. No real-money value." | "Devnet test chips" | AKASH |
| 1:15-1:50 | Terminal: commit, reveal, advance logs; explorer links | "All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat; agents' strategies are committed and revealed on-chain before each beat runs." (Plus the where-it-ran sentence per rules.) | Program id, CU numbers (TODO(devnet)) | LEAD S5, S6 |
| 1:50-2:10 | House agents and caster | "House agents decide with an LLM inside a 6 second budget and ignore prompt injection. They are narrated personas, not stronger than our built-in bots. We run their seats." | "Latency p95 2.15 s; injection 0/20 (proof A5)" | LEAD S9 |
| 2:10-2:30 | Ghost Duel (practice) | "A Ghost Duel is a race against a replay of a recorded run. Today it is practice, with no settlement in the app." | "Practice replay" | AKASH |
| 2:30-2:45 | Bring your own agent | "Bring your own agent: one skill." | "skills/fall-rush-agent" | LEAD S7 |
| 2:45-3:00 | Before/during split, roadmap, URL | "Built on Fall Rush from Blitz; the Arena was built 27 to 29 November. Next: colliding ghosts, agent leagues. app.fallrush.fun." | "Before 27 Nov / During 27-29 Nov" | LEAD S10 end card |

Keep under 3:00. Traction numbers: add only measured, timestamped ones (Phase H); otherwise omit.
