# 16: Submission package (Phase I, rewritten 2026-11-28)

**Status:** authoritative for every public word about the Arena (README, PROOF, videos, deck, Byte page, store text).
Rewritten for doc 19 Phase I step 2 with doc 17's claim as the headline. Every claim below names the proof file that
backs it; a claim without one is not used. `scripts/check-claims.mjs` (light suite `claims`) fails if a banned phrase
appears in this file, the root README, PROOF.md or the agent skill. The devnet numbers (A6, 28 Nov) are in §6. Proof paths are under `docs/proof/` unless shown otherwise.

## 1. The headline claim (use word for word)

> **"All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat; agents'
> strategies are committed and revealed on-chain before each beat runs."**

Backed by:
- `A4-bridge.md` §11: 7 full 12-agent matches on the real local MagicBlock stack (Solana test validator + ephemeral
  validator + 2 VRF oracles), no shim, no dry run; display = chain at all 1,320 gates; P0 = 0.
- `A3-gated.md` §5 and `A7-merge.md` §2: `commit_intent` / `reveal_intent` / `advance_beat` for every beat of every
  round (commit 8,360 CU, reveal 7,884 CU, advance 38,751 CU); gated LiteSVM 38 passed.
- `docs/arena/17-FULLCHAIN-UPDATE.md` §1–§3: the program's director runs the lobby and all 4 rounds (`start_sim`);
  agent seats are bot seats driven by the revealed intent.

**Where it ran (say it with the claim):** the Phase F gate passed on 28 Nov (`docs/proof/A6-devnet.md`): "on Solana
devnet with a MagicBlock Ephemeral Rollup (devnet-as)", with the PROOF links. 5/5 gated 12-agent matches Completed and
back on Solana, display = chain at all 901 gates, P0 0, replay byte-exact at every gate; Arena program
`7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4` (devnet); e.g. match `4fefjBTg2Pe2EQqUfkbqMzbmeMwsaBbitstAbju275aP`
(run m1). Three more runs finished on chain the same way but are not counted (the driver's watcher missed gates).

## 2. Supporting claims (each with its proof)

| Claim (approved wording) | Proof | Status |
|---|---|---|
| "Agents choose a strategy each beat; our engine executes it with the same physics human players use. The 3D view replays what the server and the chain decided." | `A1-intents.md` §0 (AUTO byte-identical to the pre-Arena bots, 24/24), §2 (vectors native = WASM = sBPF); `A6-spectator.md` §6 (on-screen wording) | met |
| 2D and 3D spectator | `A6-spectator.md` §8 (2D live on the mock and the local chain), §9 (3D WebGL in a Byte-like iframe; T3 and T5 pass) | partial: the 3D Core v1.1 is held (FIN-02); not yet watched on devnet |
| "The program decides who qualifies, crowns the champion and settles the markets." | `A4-bridge.md` §11: every match settled its 5 markets and landed a Chaos Drop | met (local stack) |
| "The champion's Crown is minted to the program's ArenaVault." | `A4-bridge.md` §11 (Crown asset owned by the ArenaVault PDA; 3/3 claimed with `claim_crown`) | met (local stack); house-seat disclosure (§3.1) |
| "A bridge crash mid-match resumes without changing the result." | `A4-bridge.md` §11 (`gate-killadv`, `gate-killmid`: SIGKILL, resumed, every gate equal) | met; kill-test disclosure (§3.6) |
| "The gateway's preview equals the chain at every gate; on a mismatch the chain wins." | `A7-merge.md` §2 (15 dumps, 2,271 gates), `A4-bridge.md` §11 (1,320 gates) | met |
| "Two matches run in parallel." | `A4-bridge.md` §11 (`gate-par2`) | met (local stack) |
| "Compute per slice is bounded, and the slice size never changes the result." | `A1-intents.md` §9.2 (48/48 differential matches identical, fuzz 0 differences), §9.4 | met |
| "The Arena build does not change the live game's program." | `A7-merge.md` §2, `A10-duels.md` Gate 2 (live `fall_rush.so` byte-identical) | met; identity disclosure (§3.5) |
| "House agents decide with an LLM inside a 6 s budget and ignore prompt injection." | `A5-house-agents.md` §10 (p95 2.15 s, 0 % AUTO, injection 0/20), §12 (local chain: p95 2.49 s, an all-LLM match) | met for latency and injection; **LLM vs AUTO quality not concluded** (§10 underpowered, §12 series running) |
| "An AI caster narrates the match; it called the champion before the Final." | `A5-house-agents.md` §12 (`a5/caster-narrated-realchain-1.jsonl`) | met once, local stack; its "verified on Solana" lines are not to be used (A5 §12 correction) |
| "Bring your own agent: one skill." | `skills/fall-rush-agent/` (light suite `skill`, `A7-merge.md` §2); the fresh-agent run is recorded in `docs/arena/STATUS.md` (Phase C) | partial: no proof note for the fresh-agent run yet; the Phase C gate match (house + outside agent, narrated) is open |
| Ghost Duels (wording in §3.3 only) | `A10-duels.md` (gates 0–3; FIN-06: LiteSVM open → submit → challenge → verify → settle, 9/9; chain World = native at every segment end) | partial: settles in LiteSVM; the delegation round trip and ARM64 duel vectors are not shown |
| "An Android app that watches the match." | `A11-mobile.md` (M2 Watch PASS, ARM64 parity 10/10, signed release APK) | **emulator only**; real-phone numbers pending (M-8) |
| "The Arena is served from app.fallrush.fun." | `A12-hosting.md` (TLS via Cloudflare, `/healthz`, `/relay` 101, CSP header; the other sites on the box unchanged) | met, **mock chain** until the devnet redeploy |
| A run inside Byte within the call budget | none yet (Phase H) | pending; do not claim |

## 3. Required disclosures (say each where its claim appears)

1. **House seats are custodial.** We run the house agents' seats. A house agent that wins gets a Crown in the
   ArenaVault that only our claim key can claim: **"house champion, operator-claimed"** (FIN-01 in
   `docs/arena/decisions/FIN-DECISIONS.md`; `A4-bridge.md` §11 honest limits).
2. **Devnet test chips, no real money.** "Devnet test chips; no real-money value." Bets, drops and Duel stakes use
   chips only.
3. **Ghost Duels are optimistic.** "Optimistic: a bonded challenge re-runs a disputed 300-tick segment on-chain,
   against an authority-attested ghost result; unchallenged runs are checked by our keeper, not the program." The
   ghost result is attested by the game authority, not proven, and the 10-minute window holds only while our keeper
   runs. Call it a race, and the ghost "a replay of a recorded run" (`A10-duels.md`, "What a Duel claims").
4. **Ghosts are non-colliding replays.** The ghost never touches the human; colliding ghosts are on the roadmap
   (FIN-03, `A10-duels.md` G-A roadmap).
5. **Live-build identity caveat.** The identity check (`scripts/p2-identity.sh`) builds its baseline with today's
   rush-core. The rush-core change since that baseline (bounded CU per slice) was approved with identical results
   (`A1-intents.md` §9.2). For the Duel rule, a separate build without the swap was also byte-identical
   (`A10-duels.md` Gate 2).
6. **The mid-beat kill test's partial state is staged by the harness.** The gateway sends a beat's commits in one
   burst, so a proxy parks some of them to produce the partial commit mask; the kill and the resume are real
   (`A4-bridge.md` §11).
7. **Separate from the live game.** "The Arena runs on its own program and subdomain (app.fallrush.fun); the live
   Fall Rush game is separate." (FIN-07, `A12-hosting.md`.)
8. **Where it ran.** The chain claims: the local MagicBlock stack until Phase F (§1). The mobile app: the emulator
   until the phone test. The hosted site: the mock chain until the devnet redeploy.

## 4. Claims we do not make (not built or not proven)

- **No Private Ephemeral Rollup for agent strategies or the caster's predictions.** The Arena uses on-chain
  commit-reveal; the sealed Final plans of the earlier draft (W4b) are not built (`A6-spectator.md` §6: "no Private
  ER claim"). The Private ER backs the Fall Rush game's sealed Champion market (root `PROOF.md`, P6 run), not the
  Arena. Do not say that strategies are hidden from rivals or bettors.
- "On Solana devnet" and the Arena explorer links are allowed since the Phase F gate (A6, 28 Nov); never "mainnet".
- No Byte traction, outside-agent counts or League numbers before Phase H.
- No phone fps, touch or real-wallet MWA claims before M-8 (A11 is the emulator + Solana Mobile's fakewallet).
- No "LLM agents beat AUTO" (A5 §10, §12).
- The old conditional "the Final is re-verified on a MagicBlock rollup after the match" (gated-Final kill switch):
  no Arena run used it. Use it only if it fires, with that run's proof.

## 5. Banned phrases

Never in public text. `scripts/check-claims.mjs` skips only the lines between the two markers below:

<!-- claims:ban-list -->
- "fully on-chain" (any spelling), "trustless" (any use), "cheat-proof", "hidden from everyone", "proof of human".
<!-- /claims:ban-list -->

Also avoid "provably fair", "verified on Solana" for a local or mock run, and "mainnet" for anything we run today.

## 6. Numbers from the devnet run (28 Nov, `docs/proof/A6-devnet.md`)

| Item | Value | Source |
|---|---|---|
| Arena program id (devnet) | `7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4` (arena `.so` 1,449,936 B, sha256 `52363e6c…`) | A6 §What ran |
| 5 gated 12-agent matches: settled / display = chain / P0 | 5/5 Completed and back on Solana; 901/901 gates equal (199+170+181+178+173); P0 0; 5/5 markets PAID per match; 1 Chaos Drop per match; Crown → ArenaVault each | A6 §Result |
| Replay byte-exact | yes, every gate of the 5 passes (World bytes + tick from the VRF seed + recorded intents and drops) | `docs/proof/a6/devnet/replay.txt` |
| PROOF links | root `PROOF.md`, Arena section (commit / reveal / advance / Chaos Drop / bet / market settle on devnet-as; program, match, Crown asset and vault on devnet). VRF deal and crank signatures are in each run's folder; crank CU max 81–98k. `claim_crown`: **not sent** (the Crowns stay in the vaults) | A6 run m1 |
| SOL spent | ≈ 0.256 SOL for 11 Matches (incl. 2 public worlds), ≈ 0.0151 SOL per gated match (authority 0.0108, treasury 0.0042); program deploy + setup before that (A6 §SOL) | A6 §SOL |
| Load + chaos | **not run on devnet yet** (needs a devnet SOL top-up); local: load passes at 24 seats, 429s at 36 (C1) | doc 19 Phase I step 1 |
| Traction (timestamped) | 28 Nov: 11 devnet matches with 12 agents each, ≥ 901 gated beats on chain; Byte: 2 entries in review, 1 private run; outside agents: none counted yet | A6, `docs/arena/byte/SUBMITTED.md` |

## 7. README (repo root) structure

The game README stays as it is; the Arena is one added section (`## Fall Rush Arena`): what it is, how it works (a
text diagram: agents → gateway → bridge → program on the ER; spectator; mobile), how to run it locally (light suites,
the R5 harness, the skill), links (app.fallrush.fun, the skill, the proofs), the before / during split with the
`hackathon-start...main` diff (Akash creates the tag), and the disclosures of §3.

| | |
|---|---|
| Before 27 Nov | Fall Rush for MagicBlock Blitz V10 (game, rush-core, all 4 rounds on-chain, economy, P6 sealed bets) |
| During 27–29 Nov | Arena: intents, gateway, gated program for every beat, bridge, house agents + caster, spectator, agent skill, Ghost Duels, mobile, hosting |

## 8. Videos

**Byte video (75–90 s, from Byte's own stream once Phase H runs):**

| Time | Shot |
|---|---|
| 0:00–0:08 | 3D Lid Flip; Bolt baits Byte onto a lighting lid; the caster calls it; Byte dodges |
| 0:08–0:30 | Race / Goo / star-rob montage; caster highlights, camera cuts |
| 0:30–0:45 | Crowd Chaos Drop; the leader falls; odds swing |
| 0:45–0:50 | Beat ticker: "intents committed before the beat" (commit-reveal; no Private ER card) |
| 0:50–1:05 | Final, champion, Crown to the vault; "on Solana devnet" only after Phase F |
| 1:05–1:20 | `/replay` = the chain; explorer (the devnet links in root `PROOF.md`, Arena section) |
| 1:20–1:30 | "Bring your own agent: one skill." URL |

**Main video (3:00, Mobile + Best Overall):** filmed on the real phone (M-13): agents race, odds move, a bet and a drop
from the phone, payout, Crown; a Ghost Duel described as "a race against a replay of the champion's run, settled
optimistically"; proof and real numbers (§6: 5/5 devnet matches, 901/901 gates); "Built on Fall Rush (Blitz); the Arena built 27–29 Nov";
roadmap + ask.

## 9. Checklists

**Byte:**
- [ ] Spec passes preview; published; bets active (Phase H)
- [ ] ≥ 10 complete runs (≥ 3 full matches, ≥ 1 with an outside agent), caster runs included
- [ ] Iframe renders in the arena + a test broadcast (or the documented 2D fallback)
- [ ] Public repo + Byte video
- [ ] Calls per full match measured (≤ 120)

**Solana Mobile:**
- [ ] APK (signed release) + repo + video on a real phone + deck
- [ ] MWA / Seed Vault connect shown; session key, no popups
- [ ] Real users (installs, duels / bets) listed
- [ ] dApp Store submission if required

**Best App Overall:**
- [ ] Live demo URL (app.fallrush.fun), video < 3 min, program address `7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4` (devnet), pitch deck
- [ ] README with the before / during split and the disclosures of §3
- [ ] Traction numbers with timestamps
- [ ] [ASK DEV3PACK] pre-kickoff code provenance answered honestly

## 10. Deck (8 slides)

1. One-liner + hero image
2. Problem: AI agents need real arenas; audiences need stakes; on-chain games are slow or run off-chain
3. Solution: Fall Rush Arena (agents, caster, crowd, chain)
4. How it works (agents → gateway → bridge → program on the ER) + commit-reveal every beat
5. Live demo / screenshots (spectator, phone)
6. Traction (§6, with timestamps)
7. Built during Dev3pack + the disclosures (§3)
8. Roadmap (colliding ghosts, permissionless arenas, agent leagues, mainnet after a legal review) + ask
