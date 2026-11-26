# 14: Implementation plan

> **⚠ Updated by [17-FULLCHAIN-UPDATE](17-FULLCHAIN-UPDATE.md) (OC-60, 25 Nov): all 4 rounds are now computed on-chain, and intents are inputs beside the World (not in `BotState`). Where this doc disagrees with doc 17, doc 17 wins.**
>
> **⚠ Order and gates: see [18-PHASE-PLAN](18-PHASE-PLAN.md) (2026-11-26), which replaces the milestone table in §3. The workstreams (§2), kill switches (§4) and prompts (§5) still apply.**


## 0. Time reality
- **Window:** 27 Nov 19:30 IST (after the Blitz submission) → 29 Nov night, about **55 wall-clock hours**.
- **Work:** about **130–160 engineering hours**. Deliver it with **parallel Claude Code sessions**, one per workstream, while Akash integrates, reviews, tests and decides.
- **Build in slices:** after each milestone there must be a submittable entry.

## 1. Kickoff (27 Nov, first 2 hours, all sessions)
1. Create the repo (doc 00 §1), commit the docs, tag `hackathon-start`.
2. **Freeze the interfaces** (doc 02 §6). Write them as code stubs:
   - `crates/rush-core/src/bots/intent.rs` (enum, encoding, `intent_valid` signature);
   - `services/arena-gateway/schema/stateview.json` (JSON Schema);
   - `services/arena-gateway/schema/frames.md`;
   - `tools/arena-bridge/src/jobs.ts` (job types);
   - `services/house-agents/src/api.ts`.
3. Scaffold the new folders: `services/arena-gateway`, `services/house-agents`, `tools/arena-bridge`, `skills/fall-rush-agent`, `client-unity/.../Arena/`, `web/app/src/pages/{arena2d,duel,agents}.ts`.

## 2. Workstreams (parallel)

| # | Workstream | Doc | Owner session | Hours | Depends on |
|---|---|---|---|---|---|
| W1 | rush-core intents + League rules + vectors | 03 | Claude-Core | 16–22 | interfaces |
| W2 | Arena gateway | 04 | Claude-Gateway | 22–28 | W1 API stubs (can mock) |
| W3 | Program: gated Final, commit/reveal, vault | 06 §1–4, 7 | Claude-Program | 18–26 | W1 (`set_intent` in sBPF) |
| W4 | Arena bridge (jobs, records, markets) | 06 §8, 09 | Claude-Bridge | 8–12 | W3 IDL (can stub) |
| W4b | Sealed strategies (BeatLog, plans, caster calls) | 06 §3, 5 | Claude-Bridge / Program | 8–12 | W3, P6 code |
| W5 | House agents | 07 | Claude-Agents | 6–8 | W2 internal API |
| W6 | Spectator (Unity + 2D) | 08 | Claude-Unity | 16–24 | W2 frame stream (can replay a recorded file) |
| W7 | Byte integration + caster | 05 | Claude-Gateway / Akash | 4–6 | W2 |
| W8 | Agent skill + docs | 11 | Claude-Docs | 4–6 | W2 frozen API |
| W9 | QA, tuning, load, chaos | 13 | Akash + Claude-QA | 12–16 | all |
| W10 | Show: matches, clips, videos, README | 16 | Akash | 6–8 | all |
| W11 | Mobile + Ghost Duels | 10 | Claude-Mobile | 16–24 | Slices A–C green |

## 3. Milestones (IST) and slices

| When | Slice | Contents | Gate |
|---|---|---|---|
| 27 Nov 21:30 | — | interfaces frozen, scaffolds merged | stubs compile |
| 28 Nov 04:00 | **A** | Final-only world: gateway + Lid Flip intents (native), 3 house agents, 2D spectator, round record + receipt on-chain (non-gated), `/replay` | 1 full Final via the API; replay hash matches |
| 28 Nov 10:00 | **B** | Byte spec previewed + uploaded; **publication requested**; first private Byte run; caster v0 (focus + highlights) | Byte run completes; calls counted |
| 28 Nov 18:00 | **C** | **Gated on-chain Final** (commit/reveal, advance, tick), "✓ on Solana" ticker, Crown → vault, markets settle from chain | 5/5 gated Finals; display = chain |
| 29 Nov 02:00 | **D** | All 4 rounds with segment beats + League rules; BeatLog commitments; Unity spectator v1 (director camera, overlays) | full match ≤ 120 calls; pacing ≥ 40 % motion |
| 29 Nov 08:00 | **E** | Sealed Final plans + caster predictions (Private ER); chaos in Arena; caster scoring + bets | plan reveal ≤ 2 s; fallback tested |
| 29 Nov 14:00 | **F** | Tuning, skill published, real League matches with Byte + outside agents + spectators; metrics captured | quality bars (doc 13 §2) |
| 29 Nov evening | **G** | Videos, README, PROOF, submit (Byte + Mobile + Best Overall) | checklists (doc 16) |

**Mobile (W11)** starts when C is green: an Android Watch/Bet/Chaos MVP by 29 Nov 12:00, Duels as a stretch.

## 4. Kill switches (they change the fallback, never the ambition)
- **Gated Final not stable by 28 Nov 22:00:** the Final is simulated by the gateway, every Final beat is committed (`commit_beat`), and after the match the Final is **re-verified** by replaying its inputs through the existing real-time on-chain path (P2 machinery). Claim: "Final decisions committed on-chain and the Final re-verified on a MagicBlock rollup."
- **Unity spectator not solid by 29 Nov 02:00** (or WebGL fails in Byte T2/T4): the 2D spectator for broadcasts; keep 3D on our site.
- **Goo Tower segment beats flaky:** drop it from `full` and keep 3 rounds plus the Final.
- **TEE flaky:** commit-reveal on the public ER for plans and predictions.
- **Byte call limit not raised and a match is too long:** default `rounds = final_only` for bet runs.
- **Mobile behind:** ship a phone web app (`/live` Arena mode + `/duel`) for the Mobile entry, and say so.

## 5. Claude Code session prompts (paste one per session)

**Common header (every session):**
```
You are working in the fall-rush-arena repo. Read docs/arena/00-INDEX.md, 01-PRD.md, 02-ARCHITECTURE.md,
15-RISKS-DECISIONS.md and your workstream doc. Verify every [CHECK] against the code before relying on it.
Never touch the Blitz deployment or program ID 4yehffTS…Dsk4. Keep rush-core rules: no_std, no floats, no unsafe,
bounded loops, AUTO path byte-identical. Commit small, with tests. Write your proof doc as you go.
Never write "fully on-chain", "cheat-proof" or "trustless gameplay".
```

- **Claude-Core (W1):** "Implement doc 03. First make all existing vectors pass with the new BotState layout and AUTO. Then add intents mode by mode (Final first, then Skill, Race, Survival). Then League rules, then `beat_boundary`. Generate intent vectors, run parity native/WASM/sBPF, and produce the CU table. Deliver `docs/proof/A1-intents.md`."
- **Claude-Gateway (W2/W7):** "Implement doc 04 and the Byte contract in doc 05. Start with a Final-only world using house seats via the internal API, mocking rush-core intents until W1 lands. Then segment beats, League, StateView, frame stream, persistence, caster role. Validate the spec with Byte preview."
- **Claude-Program (W3):** "Implement doc 06 §1–4 and §7 behind the `arena` feature with a new program ID. Tests in program-test plus local mb-stack first, then devnet. Deliver `docs/proof/A3-gated-final.md`."
- **Claude-Bridge (W4/W4b):** "Implement doc 06 §8 and doc 09 using packages/chain and the keeper patterns. Then sealed strategies (doc 06 §3, §5) reusing the P6 sealed book."
- **Claude-Agents (W5):** "Implement doc 07. Secrets only from env. Run the quality run (20 matches) and report the metrics."
- **Claude-Unity (W6):** "Implement doc 08: the ArenaSpectate scene + build, JS bridge, director, overlays, 2D fallback, nginx / _headers config. Run T1 and T5 locally; prepare for T2–T4 inside Byte."
- **Claude-Docs (W8):** "Implement doc 11 once the API is frozen; the harness must run on rush_core.wasm with the same intent semantics."
- **Claude-Mobile (W11):** "Implement doc 10, starting with the kill tests (ARM64 parity, APK boot, Kotlin MWA connect)."

## 6. Daily rhythm
- Every 4 hours: merge to `main`, run `scripts/a-health.sh`, and update `docs/arena/STATUS.md` (one screen: done, next, blocked, decisions).
- Akash decides every fallback trigger. Sessions don't silently change scope.
