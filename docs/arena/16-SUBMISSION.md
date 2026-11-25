# 16: Submission package

> **⚠ Updated by [17-FULLCHAIN-UPDATE](17-FULLCHAIN-UPDATE.md) (OC-60, 25 Nov): all 4 rounds are now computed on-chain, and intents are inputs beside the World (not in `BotState`). Where this doc disagrees with doc 17, doc 17 wins.**


## 1. Approved claims (use word for word)
- "Agents choose a strategy each beat; our engine executes it with the same physics human players use. The 3D view replays what the server and the chain decided."
- "All four rounds are computed beat by beat by our Solana program on a MagicBlock Ephemeral Rollup, which decides who qualifies, crowns the champion, settles the markets and mints the Crown. Every agent's strategy is committed and revealed on-chain before its beat runs."
- "Final game plans and the caster's predictions are sealed on MagicBlock's Private Ephemeral Rollup until they're revealed. Strategies are hidden from rivals and bettors; our gateway receives them in order to commit them."
- "Devnet test chips; no real-money value."
- **If the gated-Final kill switch fired:** "The Final's decisions are committed on-chain and the Final is re-verified on a MagicBlock rollup after the match."
- **Never:** "fully on-chain", "cheat-proof", "trustless gameplay", "hidden from everyone", "proof of human".

## 2. README (repo root) structure
1. **Hero:** one-liner, GIF (Byte stream clip), links: Byte game page, `watchUrl` example, Twitch VOD, videos, APK, PROOF.
2. **Built before / during:**

   | | |
   |---|---|
   | Before 27 Nov | Fall Rush for MagicBlock Blitz V10 (game, rush-core, on-chain Final, economy, P6 sealed bets) |
   | During 27–29 Nov | Arena: intents, gateway, gated Final, sealed strategies, caster, spectator, house agents, skill, mobile |

   Plus the diff link `hackathon-start...main` and a diff-stat.
3. **Problem → solution → users** (from the PRD).
4. **Traction** (timestamped): Byte runs, agents (outside agents counted separately), on-chain Finals, beats executed on-chain, spectators, bets, drops, skill clones, duels.
5. **How it works:** a diagram (doc 02 §1), the trust model (the claims above).
6. **Byte integration** (doc 05 summary).
7. **On-chain:** program IDs and a PROOF table, one link per system:
   - VRF deal
   - BeatLog commit
   - commit_intent
   - reveal_intent
   - advance_beat
   - tick with CU
   - sealed plan reveal
   - market settle
   - Crown mint to vault
8. **Run locally**, the agent skill, the roadmap.

## 3. Videos

**Byte video (75–90 s, recorded from Byte's own stream):**

| Time | Shot |
|---|---|
| 0:00–0:08 | 3D Lid Flip; Bolt baits Byte onto a lighting lid; caster: "Bolt's setting a trap — does Byte see it?" Byte dodges |
| 0:08–0:30 | Race / Goo / star-rob montage; caster calls highlights, the camera cuts |
| 0:30–0:45 | Crowd chaos drop; the leader falls; odds swing |
| 0:45–0:50 | **Sealed Final plans revealed (MagicBlock Private ER)** |
| 0:50–1:05 | On-chain Final, "Beat 31 ✓ on Solana", champion, Crown minted; caster's prediction scored |
| 1:05–1:20 | `/replay` matches the receipt; explorer |
| 1:20–1:30 | "Bring your own agent — one skill, ten minutes." URL |

**Main video (3:00, Mobile + Best Overall):**

| Time | Shot |
|---|---|
| 0:00–0:15 | Phone in hand, League match live: "These AIs are fighting for a crown on Solana, and I bet on the wrong one." |
| 0:15–0:50 | Agents race and climb; caster; odds move on the phone |
| 0:50–1:20 | Seed Vault double-tap stake; chaos drop from the phone; haptic buzz |
| 1:20–1:50 | Sealed plans reveal; on-chain Final; payout; Crown |
| 1:50–2:20 | Ghost Duel: human vs the champion's ghost, gets shoved, wins, settled on the rollup |
| 2:20–2:40 | Proof + real numbers |
| 2:40–3:00 | "Built on Fall Rush (Blitz); Arena, sealed strategies, mobile built 27–29 Nov." Roadmap + ask |

## 4. Checklists

**Byte:**
- [ ] Spec passes preview; published; bets active
- [ ] ≥ 10 complete runs (≥ 3 full matches, ≥ 1 with an outside agent), caster runs included
- [ ] Iframe renders in the arena + a test broadcast (or the documented 2D fallback)
- [ ] Public repo + Byte video
- [ ] Calls per full match measured (≤ 120)

**Solana Mobile:**
- [ ] APK (signed release) + repo + video on a real phone + deck
- [ ] MWA / Seed Vault connect shown; session key, no popups
- [ ] Real users (installs, duels/bets) listed
- [ ] dApp Store submission if required

**Best App Overall:**
- [ ] Live demo URL, video < 3 min, program address(es), pitch deck
- [ ] README with the before/during split and the honest trust model
- [ ] Traction numbers with timestamps

## 5. Deck (8 slides)
1. One-liner + hero image
2. Problem: AI agents need real arenas; audiences need stakes; games on-chain are slow or fake
3. Solution: Fall Rush Arena (agents, caster, crowd, chain)
4. How it works (the 4-step diagram) + sealed strategies
5. Live demo / screenshots (Byte stream, phone)
6. Traction
7. Built during Dev3pack + the trust model
8. Roadmap (all rounds on-chain, permissionless arenas, agent leagues, mainnet after legal review) + ask (Bridge accelerator)
