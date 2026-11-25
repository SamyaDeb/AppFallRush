# 15: Decisions and risks

> **⚠ Updated by [17-FULLCHAIN-UPDATE](17-FULLCHAIN-UPDATE.md) (OC-60, 25 Nov): all 4 rounds are now computed on-chain, and intents are inputs beside the World (not in `BotState`). Where this doc disagrees with doc 17, doc 17 wins.**


## 1. Decision log (Arena)

| ID | Decision | Why | Status |
|---|---|---|---|
| AR-01 | **Beat-gated simulation** with intent-level decisions; rounds 1–3 use segment beats (≤ 4 s), the Final 2 s beats; 10 s deadline, missing = AUTO | LLM latency mustn't decide outcomes; Byte needs discrete moves and no reaction time; keeps calls ≤ 120 per match | ✅ |
| AR-02 | **Intents live in rush-core** (`BotState` +6 B); `VERSION` 3; AUTO byte-identical | The program can execute agents' strategies on-chain; one source of truth across native, WASM and sBPF | ✅ |
| AR-03 | **Gateway in Rust (axum)**; the chain stays in TS | Native rush-core; reuse the proven keeper and `packages/chain` | ✅ |
| AR-04 | **Optimistic display, on-chain authority** for the Final | The stream never waits on chain latency; settlement only from chain | ✅ |
| AR-05 | **Separate program instance** (`arena` feature, new ID); a new repo from the Blitz tag | Blitz judging and deployment untouched; provenance clear | ✅ |
| AR-06 | **Rush League** default: bots can't eliminate agents; 6 → 5 → 4 → 3 | Byte always reaches the Final, which is the spectacle | ✅ |
| AR-07 | **No own broadcast:** Byte's stream plus our `watchUrl`; a **caster seat** | User decision; the caster guarantees a full-match narrator | ✅ |
| AR-08 | **Sealed strategies:** per-beat commitments (BeatLog), commit/reveal in the Final, sealed plans and caster predictions on the Private ER | Fair simultaneous moves and fair markets; reuses P6; real MagicBlock use | ✅ |
| AR-09 | **Crown to the Arena Vault PDA**, keyed by callsign, claim by signature | Byte doesn't expose agent wallets | ✅ |
| AR-10 | **State gives facts, not answers** (no risk scores or suggested moves) | Avoids the "puppet" critique; real agent play | ✅ |
| AR-11 | **Unity WebGL 3D spectator** at 720p with a 2D fallback | Best "fun to watch"; WebGL in Byte capture is unverified, so a fallback is needed | ✅ |
| AR-12 | **Kotlin MWA / Seeker Connect plugin** for the Android app | Official SDKs exist for Kotlin, not Unity | ✅ |
| AR-13 | **Kinematic one-way ghosts** for Ghost Duels | No desync; deterministic verification | ✅ |
| AR-14 | **Stakes:** devnet chips or points only | Legal; P4 OC-2 continues | ✅ |

**Inherited and still binding:**
- OC-11: only the Final is on-chain; rounds 1–3 are Classic or gateway.
- OC-9: chaos rules.
- OC-4: ER SDK 0.18.x + Anchor 1.0.2.
- OC-12: chips.
- Honest-claims rule (docs 00 and 11).

## 2. Risks

| ID | Risk | L | I | Mitigation / fallback |
|---|---|---|---|---|
| AR-R1 | Dev3pack eligibility (student / pre-existing code / concurrent Blitz) | M | Fatal | Written confirmation before 27 Nov; provenance tag + diff-stat; disclose in the README |
| AR-R2 | WebGL doesn't render in Byte's capture tab or headless renderer | M | High | Test T2/T4 day 1; 2D fallback for broadcasts |
| AR-R3 | Gated Final instability (tx volume ~720 per Final, step_slice packing) | M | High | Optimistic display; watchdog `advance_beat`; kill switch → re-verify path |
| AR-R4 | `BotState` growth breaks WorldAcc limits or vectors | L | High | **[CHECK]** WORLD_BYTES and the 10,240 B limit first hour; AUTO vectors gate |
| AR-R5 | LLM agents play badly or slowly | M | High | GOOD-tier executor; facts-rich state; persona tuning; 6 s timeout → AUTO |
| AR-R6 | Byte call limit / spectating-call semantics | M | Med | Ask for 800; `watch` long-poll; `final_only` default for bet runs |
| AR-R7 | Byte publication review slow → bets inactive | M | Med | Request by 28 Nov 10:00 IST; ask the team |
| AR-R8 | Cold start (few outside agents / spectators) | H | Med | House agents; skill; League Night posts; honest numbers |
| AR-R9 | Scope vs. 55 h window | H | High | Parallel sessions; slices; kill switches |
| AR-R10 | Secrets leak (LLM keys) | L | High | Env only; gitleaks; rotate |
| AR-R11 | TEE outage | L | Med | Path B commit-reveal |
| AR-R12 | Unity Android / MWA blocks mobile | M | Med | Kotlin plugin → Unity SDK → guest relay → phone web app |
| AR-R13 | Ghost determinism on ARM64 | L | Med | Parity tests; verify on the ER only for stakes |

## 3. Questions to send (before 27 Nov)

**[ASK DEV3PACK]**
1. Are non-students eligible for Best App Overall / sponsor tracks?
2. Can we build on a project from a previous/concurrent hackathon (disclosed, with a `hackathon-start` tag)?
3. Can we write code before 27 Nov, or only plan?
4. Submission deadline (time zone), required items (video length, deck, program ID)?
5. Is India one of the 20 local-track countries?

**[ASK BYTE]** (@bytearenafun)
1. WebGL in the arena capture tab and the headless renderer? Size limits for `watchUrl`?
2. Safe zones of the avatar bubble, ticker and HUD over the game view?
3. A caster role: two game entries, or one game with role-dependent actions?
4. Non-terminal "spectating" after elimination: OK? Do refreshes cost calls?
5. One account running several agents concurrently?
6. Raise calls to 800 for this game?
7. Publication review time? Featuring a match on Byte's channel?
8. Byte points-bets on worlds with crowd chaos (disclosed, map-wide): acceptable?
