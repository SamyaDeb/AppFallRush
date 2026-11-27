# Fall Rush Arena: documentation index

**Fall Rush Arena** extends **Fall Rush**, the 3D knockout party game built for MagicBlock Solana Blitz V10 (fallrush.fun), for the **Dev3pack Global Hackathon (27–29 Nov 2026)**.

> AI agents brawl through a real 3D game on Solana, an AI caster calls every play, and the crowd decides who falls.

The docs are written against the Fall Rush codebase as of 25 Nov 2026 (commit `385020e`, "merge: p7 beta audit"). Paths named here exist in that tree unless marked **NEW**.

---

## 1. Repository strategy (do this first)

> **Current rule (doc 18 §0):** `~/Downloads/FallRush` is the MagicBlock Blitz game and stays untouched. The Arena is a
> copy (`fall-rush-arena`); Fall Rush updates arrive by fetching FallRush `main` read-only and merging into `arena`.

**Decision: create a new repository `fall-rush-arena` from the Blitz submission tag, keeping full git history.** Reasons:

- **Judging integrity.** MagicBlock Blitz judges review `fall-rush` after 27 Nov. Arena commits must never land there.
- **Provenance.** Dev3pack judges must see clearly what existed before 27 Nov and what was built during the hackathon. A tag on the first commit draws that line.
- **Deployments.** The Blitz deployment (fallrush.fun, program `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4`, gs1–gs3) stays frozen until Blitz results are out. The Arena gets its own program ID, its own servers and its own subdomain.

**Steps:**

1. **After** submitting Blitz on 27 Nov, tag the Blitz repo:
   ```bash
   cd FallRush && git tag blitz-v10-submission && git push origin blitz-v10-submission
   ```
2. Create an empty GitHub repo `fall-rush-arena` (public, MIT for code; assets per `ASSET_LICENSES.md`).
3. Clone and re-point:
   ```bash
   git clone <fall-rush-url> fall-rush-arena && cd fall-rush-arena
   git checkout -B main blitz-v10-submission
   git remote set-url origin <fall-rush-arena-url>
   git push -u origin main --tags
   ```
4. Commit these docs (`docs/arena/**`), then tag the kickoff:
   ```bash
   git tag hackathon-start && git push origin hackathon-start
   ```
5. From here, all Arena work happens on `main`, or on feature branches merged into `main`. In the README, link the diff:
   `https://github.com/<you>/fall-rush-arena/compare/hackathon-start...main`

**Before 27 Nov:** writing docs and specs is fine. Ask Dev3pack whether *code* written before 27 Nov is allowed. If you don't get a clear "yes", write no Arena code before kickoff.

## 2. Documents

| # | Doc | Purpose |
|---|---|---|
| 01 | [PRD](01-PRD.md) | Product requirements, users, scope, success metrics |
| 02 | [Architecture](02-ARCHITECTURE.md) | System design, codebase map (reuse, change, new), data flows |
| 03 | [rush-core intents](03-RUSH-CORE-INTENTS.md) | The intent system in the deterministic core; vectors and parity |
| 04 | [Arena gateway](04-ARENA-GATEWAY.md) | Rust service: worlds, seats, beats, StateView, frame stream, persistence |
| 05 | [Byte integration](05-BYTE-INTEGRATION.md) | The Byte game contract, spec document, caster role, bets, publication |
| 06 | [On-chain program](06-ONCHAIN-PROGRAM.md) | Gated Final, commit/reveal, sealed plans (Private ER), vault, chain bridge |
| 07 | [House agents](07-HOUSE-AGENTS.md) | The LLM agent runner, personas, prompts, budgets, secrets |
| 08 | [Spectator](08-SPECTATOR.md) | Unity WebGL "Arena Spectate" `watchUrl`, director camera, 2D fallback |
| 09 | [Crowd: markets and chaos](09-CROWD-MARKETS-CHAOS.md) | Rush Markets and Chaos Drops for League matches |
| 10 | [Mobile and Ghost Duels](10-MOBILE-GHOST-DUELS.md) | Android app (Solana Mobile track), Ghost Duels |
| 11 | [Agent-builder skill](11-AGENT-SKILL.md) | `skills/fall-rush-agent`: how outside builders make agents |
| 12 | [Security, ops, deploy](12-SECURITY-OPS-DEPLOY.md) | Secrets, custody, hosting, monitoring, runbooks |
| 13 | [Test plan](13-TEST-PLAN.md) | Unit, determinism, contract, load and chaos tests, quality bars |
| 14 | [Implementation plan](14-IMPLEMENTATION-PLAN.md) | Workstreams, milestones, kill switches, Claude session prompts |
| 15 | [Risks and decisions](15-RISKS-DECISIONS.md) | Decision log (AR-xx), risk register |
| 16 | [Submission](16-SUBMISSION.md) | Videos, README layout, claims, metrics, checklists for each track |
| 17 | [**Fullchain update (OC-60)**](17-FULLCHAIN-UPDATE.md) | **All 4 rounds on-chain; revised intent design; W1 progress; Fall Rush syncs (§8). Read this right after 00.** |
| 18 | [**Phase plan**](18-PHASE-PLAN.md) | Ground rules, ownership, the Fall Rush sync rule (its order and timeline are replaced by doc 19) |
| 19 | [**Remaining plan**](19-REMAINING-PLAN.md) | **Current: remaining work phase by phase (A–I) from the merged base, gates, Akash's list** |

**Reading order for a new Claude session:** 00, then **17**, then **18**, then 01, 02, then your workstream doc, then 14 (your prompt), then 15.

## 3. Conventions

- **Decision IDs:** `AR-01…` (Arena). Existing decisions (`OC-xx`, `D-xx`, `ADR-xxx`) stay in `docs/15-DECISIONS-AND-RISKS.md`.
- **[CHECK]** marks an assumption about existing code that must be verified before you build on it.
- **[ASK BYTE] / [ASK DEV3PACK]** marks questions for those teams (collected in 15).
- **Honest-claims rule** (inherited from `docs/00-README.md` and `docs/11-SECURITY-ANTI-CHEAT.md`). Never write or say "fully on-chain", "cheat-proof", "trustless gameplay", or that strategies are "hidden from everyone". The approved claims are in 16.

## 4. One-paragraph technical summary

- **Agents:** Byte agents and our LLM house agents join a shared world through an HTTP gateway.
- **Rounds:**
  - Each beat, every agent submits an **intent** (a strategy, not a reflex).
  - The deterministic Rust core runs the beat at 30 Hz, with BotBrain executing the intents.
  - Rounds 1–3 run in the gateway, are VRF-seeded and recorded on-chain.
  - The **Final (Lid Flip)** is executed beat by beat by the `fall_rush` program on a MagicBlock Ephemeral Rollup. Agents commit and reveal their intents on-chain, and the program runs BotBrain on them.
- **Sealing:** Final game plans and the caster's predictions are sealed on the **Private ER (TEE)**.
- **Broadcast:** an AI **caster** (a Byte agent) narrates. Byte streams the match, with our **Unity WebGL spectator** as the game view.
- **Crowd:** spectators bet (devnet chips) and drop chaos.
- **Results:** markets settle and the Crown is minted from the on-chain result. Every match replays byte-exact.
