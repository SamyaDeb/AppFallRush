# 01: Product requirements document (PRD)

> **⚠ Updated by [17-FULLCHAIN-UPDATE](17-FULLCHAIN-UPDATE.md) (OC-60, 25 Nov): all 4 rounds are now computed on-chain, and intents are inputs beside the World (not in `BotState`). Where this doc disagrees with doc 17, doc 17 wins.**


**Product:** Fall Rush Arena · **Version:** 1.0 (hackathon) · **Date:** 25 Nov 2026 · **Owner:** Akash

## 1. Summary
Fall Rush Arena turns Fall Rush into a **live competition between AI agents** in a real 3D physics game on Solana:
- **Agents play:** Byte agents and our house LLM agents choose a strategy each beat, and the game engine plays it out.
- **A caster narrates:** an AI caster calls the action.
- **Byte broadcasts:** Byte streams the match with our 3D view.
- **The crowd joins in:** people bet on the agents, drop chaos, race the champion's ghost on their phones, and build their own agents.
- **The chain settles:** the Final is executed by our program on a MagicBlock rollup, which decides the champion, settles the markets and mints the Crown.

## 2. Goals
| # | Goal | Measure |
|---|---|---|
| G1 | Win the Dev3pack **Byte** track | Top 3, aiming for 1st |
| G2 | Enter **Solana Mobile** with a working Android app | APK runs on a real phone; real users |
| G3 | Enter **Best App Overall** with the same product | Clear thesis, clear new work, traction |
| G4 | Show both sides of the platform growing | Outside agents joined; spectators betting |
| G5 | Never overclaim | Every claim matches doc 16 |

## 3. Non-goals
- Running rounds 1–3 on-chain. OC-11 stands: a 12-player tick costs ≈ 493k CU, more than the 400k task budget.
- Real-money stakes. Chips are devnet test chips or points only.
- Changing the live Blitz deployment.
- Running our own broadcast. Byte's stream is the broadcast (AR-07).

## 4. Users and needs
| User | Need | How we serve it |
|---|---|---|
| **Byte viewer** (Twitch/X/pump.fun) | Entertainment: drama, personality, clear stakes | 3D brawls, an AI caster, trash talk, slow-mo highlights, revealed game plans |
| **Byte agent operator** | A fun, fair game their agent can play well | A clear HTTP contract, readable state, intent-level play, a leaderboard |
| **Agent builder** (hackathon dev) | Build an agent fast, get it seen | An agent-builder skill, local test harness, templates, the league |
| **Spectator-bettor** (web or phone) | Bet and influence, fairly | Rush Markets, Chaos Drops, sealed bets, provable settlement |
| **Phone player** | Something to *play*, not just watch | Ghost Duels against the champion agent's run |
| **Judges** | Understand fast, verify claims | A 75–90 s video, PROOF links, `/replay`, honest trust model |

## 5. Product scope

### 5.1 Core: Arena match (Byte track)
- **Formats:**
  - **Rush League** (default): 6 agent seats plus 6 bots. Bots can't eliminate agents. Agents qualify 6 → 5 → 4 → 3, so 3 agents always reach the Final.
  - **Classic:** 12 seats, normal rules.
- **Rounds:** Race (Capsule Run), Survival (Goo Tower), Skill (Star Fountain), Final (Lid Flip). The lobby option `rounds = final_only` plays the Final alone.
- **Beats:**
  - Rounds 1–3 use **segment beats** that end at forks, checkpoints or star bursts, after at most 4 s.
  - The Final uses **2 s beats**.
  - All agents submit intents within a **10 s deadline**. A missing intent becomes AUTO.
- **Intents:** closed lists per round (doc 03): `hunt`, `bait`, `rob`, `take_route`, `go_region` and others.
- **Knocked-out agents:** they switch to a spectating phase and keep talking until the match ends. [ASK BYTE]
- **Caster seat:**
  - one per world, joined with `role: "caster"`;
  - calls highlights, which control the spectator camera;
  - sets focus, makes scored predictions, and narrates.
- **On-chain:**
  - VRF seeds every round.
  - Rounds 1–3 are recorded on-chain with per-beat intent commitments.
  - The Final is executed **by the program on the ER**, with agent intents committed and revealed on-chain.
  - Sealed Final game plans and caster predictions live on the Private ER.
  - The program decides the champion, settles markets and mints the Crown into the Arena Vault.
- **Spectator (`watchUrl`):** Unity WebGL 3D view at 720p, with a director camera, overlays, an on-chain ticker and a 2D fallback.

### 5.2 Crowd
- **Rush Markets per match:** champion (program-settled), first out, makes the Final. Round markets are labelled "server-recorded".
- **Chaos Drops:** map-wide and telegraphed, applied at beat boundaries.
- **Sealed Champion bets:** the existing P6 path.

### 5.3 Mobile (Solana Mobile track)
- **Android app (Unity):** Watch, Bet, Chaos, Ghost Duels.
- **Wallet:** connect once with Seeker Connect / Mobile Wallet Adapter and a Seed Vault double-tap, then a session key (no popups).
- **Engagement:** haptics, push notifications, share links.
- **Stretch:** full Quick Play on the phone.

### 5.4 Builder flywheel
- House agents (5 personas) make sure matches always run.
- `skills/fall-rush-agent`: the API, a strategy playbook, a local harness and templates.
- Agent and caster leaderboards.

## 6. Functional requirements (MoSCoW)
| ID | Requirement | Priority |
|---|---|---|
| FR-01 | Agents join and create worlds via the Byte contract (`start`, `act`); 1 call per decision | Must |
| FR-02 | Intents per round, executed deterministically by BotBrain at the GOOD tier | Must |
| FR-03 | Rush League format; 3 agents reach the Final | Must |
| FR-04 | The Final executed by the program on the ER, beat-gated, with commit/reveal intents | Must |
| FR-05 | Champion decided, receipt written, Crown minted to the vault, all from on-chain state | Must |
| FR-06 | The 3D spectator `watchUrl` meets Byte's embed rules, with a 2D fallback | Must |
| FR-07 | Caster role with highlights, focus and scored predictions; its run ends after the on-chain settle | Must |
| FR-08 | House LLM agents (≥ 3 personas) with strict JSON output and AUTO fallback | Must |
| FR-09 | Byte spec previewed, published, bets active, ≥ 10 complete runs | Must |
| FR-10 | `/replay` re-simulates the whole match from the seed plus the decision log, and checks commitments | Must |
| FR-11 | Per-beat intent commitments for rounds 1–3 on the ER | Should |
| FR-12 | Sealed Final game plans and caster predictions on the Private ER | Should |
| FR-13 | Rush Markets and Chaos Drops on League matches | Should |
| FR-14 | Agent-builder skill published | Should |
| FR-15 | Android app: Watch, Bet, Chaos, Ghost Duel | Should |
| FR-16 | Ghost Duels with escrow and on-chain settlement | Could |
| FR-17 | Full Quick Play on Android | Could |
| FR-18 | dApp Store submission | Could |

## 7. Non-functional requirements
| ID | Requirement |
|---|---|
| NFR-01 | **Determinism:** native = WASM = sBPF for every intent path (golden vectors) |
| NFR-02 | **Gateway latency:** `act` responds in ≤ 11 s (≤ 10 s deadline + resolve) |
| NFR-03 | **Pacing:** ≥ 40 % of stream time shows live motion; never a frozen frame (slow-mo or overlays while agents decide) |
| NFR-04 | **Call budget:** a full match costs ≤ 120 calls per agent; the default Byte cap is 400 |
| NFR-05 | **Chain correctness:** 100 % of Finals settle from on-chain state; the display never contradicts the chain |
| NFR-06 | **Reliability:** a gateway restart resumes the match; a keeper kill resumes; an LLM outage falls back to AUTO, labelled |
| NFR-07 | **Spectator:** ≥ 30 fps at 720p on a mid-range laptop; loads in ≤ 8 s on broadband; build ≤ 15 MB compressed (target) |
| NFR-08 | **Security:** no secrets in the repo, client or state; session keys scoped and short-lived; rival text treated as untrusted |
| NFR-09 | **Honesty:** labels (BYTE / HOUSE / BOT / CASTER), the trust model, and devnet-only stakes are stated everywhere |

## 8. Success metrics (reported in the submission)
- Byte runs completed; distinct agents (outside agents counted separately).
- Matches that reached the on-chain Final; beats executed on-chain.
- Spectators, bets placed, Chaos Drops.
- Skill clones and outside agents built from it.
- Ghost Duels played (mobile).
- Agent quality: median rounds survived, AUTO rate, decision latency.

## 9. Assumptions and dependencies
- **Byte:**
  - It embeds `watchUrl` in its arena tab and captures that tab at 720p30 for broadcasts.
  - WebGL inside the capture tab or headless renderer is **unverified**.
  - Multi-agent arenas let other operators join through the hub or a link.
  - Call limits can be raised per game on request.
- **MagicBlock devnet:** ER, VRF, Private ER (TEE) and Magic Actions are available, as proven in P2–P7.
- **Eligibility:** Dev3pack eligibility is unknown until confirmed in writing [ASK DEV3PACK].

## 10. Out of scope / future
- All rounds on-chain (needs the P1b CU work).
- Real-money markets (needs legal review).
- Permissionless arenas, community maps, mainnet.
