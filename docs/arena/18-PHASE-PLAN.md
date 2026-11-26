# 18: Phase-wise implementation plan (current, 2026-11-26)

**Status:** authoritative for *order and gates*. It replaces the milestone table in doc 14 §3 (doc 14's workstream
list, kill switches and session prompts still apply). Content rules: doc 17 overrides 01–16; this doc follows 17.

## 0. Ground rules for every phase

1. **The MagicBlock game stays untouched.** `~/Downloads/FallRush` (fallrush.fun, program
   `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4`, arenas 2/3, keepers, gs1–gs3) is the Blitz entry. Never edit,
   push, build-deploy or run jobs from it. The Arena works on a **copy**: this repo, `fall-rush-arena`.
2. **How Fall Rush updates reach the Arena:** fetch FallRush `main` read-only into this repo
   (`git fetch ~/Downloads/FallRush main:refs/remotes/fr-upstream/main`) and merge it into `arena`, after a dry run
   (`git merge-tree`) and the checks in §6. Never push anything back. (The old `fallrush-local` remote points at a path
   that no longer exists; `fr-upstream` replaces it.) First sync done: merge `a003f3b` (FallRush `d0a7bfe`).
3. **Own everything:** own program ID (`--features arena`), own arenas, keepers, servers and subdomain.
4. **Honest claims** (doc 16 as updated by doc 17); **secrets** only in env / a secret manager; **small commits with
   tests**; heavy jobs one at a time under `scripts/heavy-lock.sh` (other sessions share the 8 GB machine: wait, never
   kill their jobs); **no devnet deploy or outside account without Akash's OK**.
5. **Every phase ends in a working, demoable state** (doc 14 §0) and a proof note `docs/proof/A*-*.md`.

## 1. Where we are (26 Nov)

| Item | State |
|---|---|
| Fall Rush base | all 4 rounds on-chain (OC-60), hardened (#12), live at fallrush.fun. Synced into `arena` at `a003f3b` |
| **W1** rush-core intents, League, beats, vectors | ✅ done (`f2b9f68`, decisions D-A1-1…4); verified native = WASM = sBPF; still green after the sync |
| **W3-0** program interface | ✅ frozen v1 (`c8c0c2c`, branch `arena-w3`, `docs/arena/interfaces/program-gated.md`); still valid after the sync (Arena / InputBuf layouts unchanged upstream) |
| **W2-0** gateway interfaces | ✅ done (`2f8f066`, branch `arena-w2`); needs rebase + the D-A1-1 all-agent change |
| W2a–d, W3a–c, W4, W4b, W5–W11 | not started |

What the sync changed in the plan (details: doc 17 §8):
- the Arena's long-lived committed accounts (markets, drop queue, vault) must commit through the **fee vault**
  (MagicBlock core 2.0: 10 sponsored commits per delegated account), with a top-up job;
- W3 builds on the hardened program (abort guard, sticky Completed, late-input skip, round-phase refresh, early-end
  refunds);
- W6's 2D fallback = Fall Rush's **live board** (`rc_hazards`, `web/app/src/lib/board.ts`);
- the gateway reads the chain World by **150 ms polling** (or `packages/chain` `rollup.ts`), not the subscription;
- W4 reuses the hardened keeper (`policy.ts`, RPC timeouts, `ensureFinal`), `CRANK_GATE` off for gated arenas.

## 2. Phases

Hours are engineering hours (parallel sessions); "Gate" = what must be true to leave the phase.

### Phase 0 — Foundation ✅ (done 25–26 Nov)
W1 complete; interfaces frozen (W3-0, W2-0); Fall Rush synced.
**Gate (met):** `scripts/p1-check.sh` OK; `scripts/a1-sbf.sh` 10/10 files; AUTO identical to pre-Arena (24 matches);
merged tree: 86 tests, program tests + sBPF build (A1 §8).

### Phase 1 — Gated program core + gateway preview (local only)
| Track | Work | Session | Est. h |
|---|---|---|---|
| **W3a** | `arena` feature + program ID; `ArenaGate` / intent-ring tails; `set_gate`, `join_agent`; `start_sim` gated branch (agent seats, `set_league`, no timed tasks); `tick` / `crank` stop at the gate; G-6 | W3 | 8–10 |
| **W3b** | `commit_intent` / `reveal_intent` / `advance_beat` (G-1 program-ended beats, G-3 validity at advance, G-4, G-5 drop cut); intents set from the ring in every tick / crank tx; events; errors | W3 | 8–12 |
| **W2 fixes + W2a** | rebase onto `arena`; all-agent rosters (D-A1-1: 12 agents, ladder 8 → 5 → 3 → 1; min 4); 150 ms World polling; Final-only world with house seats, preview, WebSocket frames, `/replay` | W2 | 8–10 |
| **W2b (start)** | all 4 rounds with segment beats, deadlines, persistence + restart | W2 | 6–8 |

**Gate:** a full 12-agent gated League match in LiteSVM / program-test: every beat's World hash = rush-core
`step_slice` replay of the same intents; every doc 06 §9 negative test (wrong salt, double commit, late reveal → AUTO,
advance too early, tick past the gate = no-op); feature-off `.so` byte-identical to the live build; CU table per
instruction and per crank. Gateway: preview = MockChain every beat over full all-agent matches; restart resumes to the
same hashes. Proofs `A3-gated.md`, `A2-gateway.md`.
**Kill switch:** gated mode not green by **28 Nov 06:00 IST** → doc 14 §4 fallback (the gateway simulates, beats are
committed, the match is re-verified on the rollup after the fact; honest claim adjusted).

### Phase 2 — Chain bridge + local end-to-end (Slice C, local)
| Track | Work | Session | Est. h |
|---|---|---|---|
| **W4** | `tools/arena-bridge` (TS, from `packages/chain` + the hardened keeper): create / delegate / init / `set_gate` / `join_agent` / `start_sim`; per beat commit → reveal → `advance_beat` → cranks to the gate; resume from chain; confirmations to the gateway; fee-vault commits for markets / drop queue + top-up | W4 (new) | 10–14 |
| **W2d** | gateway side of the bridge contract (jobs, idempotency, retries, the "✓ on Solana" feed) + a contract test suite W4 runs | W2 | 4–6 |
| **W3c** | settle: receipt, `finalize_match` + Magic Action Crown → **ArenaVault** (fee-vault commits), `claim_crown` | W3 | 6–8 |

**Gate:** on the local MagicBlock stack (`mb-stack`): gateway + bridge + Arena program run **3/3 full 12-agent
matches** with house-agent stubs (scripted intents), display = chain every beat, settle + Crown to the vault; a keeper
/ bridge kill mid-match resumes. Proof `A4-bridge.md`.

### Phase 3 — Agents, caster, Byte contract (Slices A–B)
| Track | Work | Session | Est. h |
|---|---|---|---|
| **W5** | house LLM agents (doc 07): personas, prompts, budgets, 6 s timeout → AUTO, keys from env; quality run (20 matches) | W5 (new) | 6–8 |
| **W2c + W7** | Byte contract endpoints, caster seat, publication prep, research of Byte's public docs ([ASK BYTE] answered or mocked) | W2 | 8–10 |
| **W8** | `skills/fall-rush-agent` (doc 11) on `rush_core.wasm` with the same intent semantics | W8 (new) | 4–6 |

**Gate:** a full match where every seat is an agent (house + one outside / Byte-mock agent) via the public API,
narrated by the caster, ≤ the Byte call budget; the skill's local harness plays a match. Proof `A5-agents.md`.

### Phase 4 — Spectator (runs in parallel from Phase 1, on recorded frames)
| Track | Work | Session | Est. h |
|---|---|---|---|
| **W6 3D** | Unity "Arena Spectate" scene + WebGL build, JS bridge to the frame stream, director camera, overlays (intents, beats, "✓ on Solana") | W6 (new) | 12–18 |
| **W6 2D** | the 2D fallback = Fall Rush's live board (`rc_hazards`, `board.ts`) fed by the Arena frames | W6 | 3–4 |

**Gate:** both views play a recorded full match and a live local match; the Byte capture tests T1/T5 locally
(T2–T4 inside Byte in Phase 6). Kill switch: 3D not solid by **29 Nov 02:00 IST** → 2D for broadcasts (doc 14 §4).

### Phase 5 — Devnet (Slice C on devnet, then D–E)
| Track | Work | Session | Est. h |
|---|---|---|---|
| Deploy | Arena program on devnet (new ID), maps uploaded, arena(s) initialised; gateway + bridge on our server / subdomain | W3 + W4 + Akash | 4–6 |
| Crowd (W9) | markets per match (fee-vault commits), Chaos Drops in gated mode (G-5), bets settle from chain | W4 | 6–8 |
| **W4b** (stretch) | sealed Final plans + caster predictions on the Private ER (Path B commit-reveal fallback) | W4 | 8–12 |

**Gate:** **5/5 gated 12-agent matches settle on devnet**, display = chain every beat, markets settle, replay
byte-exact. **Needs Akash's OK before the first deploy** (rule 4). Proof `A6-devnet.md`.

### Phase 6 — Byte live + League runs (Slice F)
Byte registration / publication (Akash's OK), first private Byte run, the caster live, watchUrl in Byte's capture
(T2–T4), outside agents via the skill, real League matches with spectators; metrics captured.
**Gate:** quality bars (doc 13 §2); Byte run completes within the call budget.

### Mobile track (Solana Mobile entry) — parallel from Phase 1, M0 → M4

The phone app is a **planned part of the Dev3pack entry** (Solana Mobile track, and the Best Overall video is filmed on
a phone), not a stretch. It runs beside Phases 1–6 in its own session (W11) and reuses the backend as each phase lands.
The app: **Watch, Bet, Chaos, and play the game on the phone (Ghost Duels)**, plus push and share links (doc 10).

**Starting point (checked 26 Nov):** nothing for Android exists yet: the Unity install has WebGL + Linux modules only
(no Android Build Support), no Android SDK / NDK / `adb` / `cargo-ndk` / Rust Android target, no touch controls in the
client, no `mobile/` folder. The Seeker / MWA wallet path has official SDKs for Kotlin, React Native / Expo and web.

**Stack decision (D-M1, Akash).** Recommended **(a)**; the track's M0 kill tests confirm it in the first hours.
- **(a) Expo / React Native shell + WebView game (recommended).** Official Solana Mobile stack (Mobile Wallet Adapter +
  Seed Vault via `@solana-mobile/mobile-wallet-adapter-protocol`), native screens for Watch list / Bet / Chaos / push /
  haptics, the 3D view and the Duel in a WebView running a mobile-tuned Unity WebGL build (2D live-board fallback).
  Builds with EAS in the cloud (no Android SDK needed locally for the APK; `adb` only to install on the phone). Lowest
  risk in the time; one codebase with the web.
- **(b) Native Unity Android (doc 10 / AR-12).** Reuses scenes natively, best Duel frame rate; needs Unity Android Build
  Support + SDK / NDK (several GB on the 8 GB machine), IL2CPP builds, `cargo-ndk` for the rush-core FFI, and a Kotlin MWA
  plugin bridged to C#. Highest risk.
- **(c) Phone web app / TWA only** (doc 14 §4 fallback): the web `/live` + Duel page installed to the home screen;
  wallet via MWA for web. Kept as the fallback whatever is chosen.

| Step | Work | Depends on | Gate | When (IST) |
|---|---|---|---|---|
| **M0 kill tests** | install the toolchain (needs Akash's OK: downloads); hello-world APK on Akash's phone; MWA connect + sign a devnet message on the device; the Unity WebGL Lid Flip scene in a phone WebView (fps); for (b): the rush-core FFI for `aarch64-linux-android` = WASM on the intent vectors | nothing | APK boots; MWA signs; Lid Flip ≥ 30 fps in the WebView (≥ 50 native) | 27 Nov |
| **M1 Watch** | match list + live 3D / 2D view from the gateway frames (W2a) and the chain ticker | Phase 1 (W2a), Phase 4 | a live local match watched on the phone | 28 Nov AM |
| **M2 Bet + Chaos** | markets and chaos from the phone: MWA once, then a session key (`packages/chain/src/session.ts` semantics), haptics on drop | Phase 5 (devnet markets) | a devnet bet settles; a chaos drop lands from the phone | 28 Nov PM |
| **M3 Play: Ghost Duels** | touch controls (left stick, dive / jump right, portrait camera, haptic lid warnings); the champion's Final as kinematic ghosts; the local run replayable byte-exact (rush-core WASM in the WebView); `open_duel` / `submit_run` / settle with optimistic verification (doc 10 §3) | rush-core ghost support (core session, below), Phase 2 (program) | a Duel played on the phone, replay = chain, settles | 29 Nov AM |
| **M4 Ship** | signed release APK, push (FCM), share link "Beat my ghost", Seeker badge if SGT check is simple, demo filmed on the real phone; dApp Store only if Dev3pack requires it | M1–M3 | Solana Mobile checklist (doc 16) | 29 Nov PM |

**Core work this needs (core session, in `crates/rush-core`):** a kinematic ghost body (`KinematicGhost`: replays a
recorded position track, pushes the player, cannot be pushed), only active when a Duel loads ghosts, so AUTO and every
vector stay identical; ghost-track vectors native = WASM = sBPF; the Duel verification step budget. Schedule: right
after Phase 1's gate, before M3.

**Kill switches (mobile):** M0 fails for (a) → (c) the phone web app; the Duel under 30 fps → Low preset, then the 2D
duel on the live board; MWA fails → web MWA, then a guest session key with MWA only for claims; ghosts misbehave →
non-colliding ghosts. Whatever happens, the entry ships **an app on a real phone that watches, bets and plays**.

### Phase 7 — QA, tuning, submission (Slice G)
- **W9 QA:** load (N matches × 12 agents + spectators), chaos (keeper / gateway / RPC kills), tuning (ROB steal
  cooldown; the weak intents in A1 §4).
- **W10 show:** videos, README (link the `hackathon-start…main` diff), PROOF, submission checklists (doc 16, with doc
  17's claim: "All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat;
  agents' strategies are committed and revealed on-chain before each beat runs.").
- **Mobile:** the release APK and the phone-filmed video come from the Mobile track (M4); QA includes the Duel on a
  mid-range Android and the wallet flow on the real phone.

## 3. Timeline (IST)

| When | Phase / gate |
|---|---|
| 26 Nov (now) | Phase 0 ✅; Phase 1 starts (W3a/b, W2 fixes + W2a); W6 can start on recorded frames; Mobile D-M1 decided |
| 27 Nov | Mobile M0 kill tests (APK on the phone, MWA sign, Lid Flip in a WebView) |
| 27 Nov 19:30 | hackathon kickoff: tag `hackathon-start` (doc 00 §1); Phase 1 gate due |
| 28 Nov 06:00 | **gated-mode kill-switch check** (Phase 1); core: rush-core ghost support starts |
| 28 Nov AM / PM | Mobile M1 Watch / M2 Bet + Chaos |
| 28 Nov 12:00 | Phase 2 gate (local end-to-end) |
| 28 Nov 18:00 | Phase 3 gate + Phase 5 devnet deploy (with OK) |
| 29 Nov 02:00 | 5/5 devnet matches; spectator kill-switch check |
| 29 Nov AM | Mobile M3 Ghost Duels playable on the phone |
| 29 Nov 14:00 | Phase 6 (Byte live, League runs); Mobile M4 release APK + phone video |
| 29 Nov evening | Phase 7 submit (Byte + Mobile + Best Overall) |

## 4. Parallel sessions and ownership

| Session | Owns (folders) | Phases |
|---|---|---|
| Core (this one) | `crates/**`, upstream syncs, plan docs | 0, sync before each phase, W1 follow-ups, rush-core ghost support for Duels |
| W3 program | `programs/**`, `docs/arena/interfaces/program-gated.md` | 1, 2 (W3c), 5 |
| W2 gateway | `services/arena-gateway/**` | 1, 2 (W2d), 3 (W2c/W7) |
| W4 bridge | `tools/arena-bridge/**` | 2, 5 |
| W5 agents | `services/house-agents/**` | 3 |
| W6 spectator | `client-unity/.../Arena/**`, `web/app/src/pages/arena*` | 4 |
| W8 skill | `skills/fall-rush-agent/**` | 3 |
| W11 mobile | `mobile/**` (+ a mobile WebGL build profile requested from W6) | Mobile track M0–M4, from Phase 1 |

Each session works in its own worktree and branch from `arena`; changes outside its folders are requested, not made.
Before a phase starts, the core session syncs `arena` (Fall Rush + merged branches) and the others rebase.

## 5. Open questions (outside the team)
- **D-M1 (Akash):** mobile stack, (a) Expo + WebView game recommended (Mobile track). Also: which Android phone for
  testing (a Seeker, or any Android 12+), and OK to install the Android toolchain (downloads, several GB for (b)).
- **[ASK DEV3PACK]** Solana Mobile track rules: APK only, or a dApp Store submission too; must it run on a Seeker.
- **[ASK DEV3PACK]** (doc 15 §3), now urgent: Arena **code was written before 27 Nov** (W1, W2-0, W3-0). Doc 00 asked
  to confirm this is allowed; if not, the provenance story (tag + diff) must say so honestly, or the work is redone
  after kickoff. Akash to ask before 27 Nov 19:30.
- **[ASK BYTE]** (doc 15 §3): WebGL in capture, caster role, call limit, publication time (W2c researches what is
  public first).

## 6. Sync checklist (Fall Rush → Arena, every time)
1. `git fetch ~/Downloads/FallRush main:refs/remotes/fr-upstream/main` (read-only on FallRush).
2. `git merge-tree --write-tree --name-only arena fr-upstream/main` → no conflicts (else resolve in a scratch worktree).
3. Merge into `arena`; run `scripts/p1-check.sh`, `scripts/a1-sbf.sh`, the program tests (`cd programs && cargo test
   --release -p fall_rush`) and a `cargo build-sbf` of `fall_rush` (both arena and live feature sets once W3 lands).
4. If `crates/rush-core/src` changed upstream: rerun the AUTO-identity diff (24 matches) and the intent QA, regenerate
   only the intent vectors if needed.
5. Note the sync in doc 17 §8 and STATUS; tell the W2/W3/… sessions to rebase.
