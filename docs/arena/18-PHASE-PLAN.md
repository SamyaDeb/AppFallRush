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
| **W2** gateway | ✅ W2-0 → W2d done on `arena-w2` (`f60f623`): server, beat driver, WebSocket frames + resume, `/replay`, all 4 rounds, all-agent rosters, saved state + restart, Chaos Drops in the preview, load test, Byte contract + caster seat (recorded mock), bridge job contract `schema/bridge-api.md` v1 + contract suite for W4; decisions Q1–Q8 approved. **Not yet rebased onto the Fall Rush sync** (~70 commits behind `arena`) |
| **W3** program | ✅ W3a + W3b done on `arena-w3` (`be4f6b9`): own program ID `7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`, gate tails, `set_gate`, `join_agent`, gated `start_sim`, commit / reveal / advance, LiteSVM parity, CU table (crank 6000 occasionally over 1.4M → resend at a lower budget). **Branched before the W1 decisions and the Fall Rush sync** (~70 behind): rebase and re-run parity. Not yet: local MagicBlock stack, gated Chaos Drops, event payload decoding, IDL, W3c |
| Mobile (W11) | session started on `arena-mobile` (prompt `docs/arena/prompts/MOBILE-PROMPT.md`) |
| W4, W4b, W5, W6, W7 (caster agent), W8, W9, W10 | not started |

What the sync changed in the plan (details: doc 17 §8):
- the Arena's long-lived committed accounts (markets, drop queue, vault) must commit through the **fee vault**
  (MagicBlock core 2.0: 10 sponsored commits per delegated account), with a top-up job;
- W3 builds on the hardened program (abort guard, sticky Completed, late-input skip, round-phase refresh, early-end
  refunds);
- W6's 2D fallback = Fall Rush's **live board** (`rc_hazards`, `web/app/src/lib/board.ts`);
- the gateway reads the chain World by **150 ms polling** (or `packages/chain` `rollup.ts`), not the subscription;
- W4 reuses the hardened keeper (`policy.ts`, RPC timeouts, `ensureFinal`), `CRANK_GATE` off for gated arenas.

## 1b. Remaining work, in order (26 Nov evening; mobile runs in its own session)

| # | Step | Who | Needs | Gate |
|---|---|---|---|---|
| R1 | **Rebase** `arena-w3` and `arena-w2` onto `arena` (Fall Rush sync + W1 decisions + plan); W3 re-runs LiteSVM parity on the new rush-core (its pins move: D-A1 changes behaviour); W2 re-runs its full suite | W3, W2 | — | both green on the rebased base |
| R2 | **W3 close-out of Phase 1:** answer W2's requests (gated `start_final` for `final_only` (approved in W2 Q3), pick one behaviour for the `elig_mask` staleness and for stepping after DONE, bump `program-gated.md` to v1.1 with a changelog), re-check throughput for 12 agent seats (12 commits + 12 reveals per RUSH beat, ≈ 3.5k small tx + 10–12k cranks per match), gated Chaos Drops (`drop_cut`), `BeatAdvanced` payload decoding, the Arena IDL | W3 | R1 | doc 06 §9 tests + a 12-agent gated League match: chain = native replay every beat |
| R3 | **W4 bridge** (new session): `tools/arena-bridge` implementing `schema/bridge-api.md` v1 (pass `tests/bridge_contract.rs`), from `packages/chain` + the hardened keeper (`policy.ts`, RPC timeouts); per beat commit → reveal → advance → adaptive crank (6000 → 4500 → 2250 → 1000 resend, as `crank.ts`); resume from chain; `BeatAdvanced.drop_cut` + DropQueue purchases to the gateway; keeper program switch `FR_PROGRAM=arena`; fee-vault commits + top-up for markets / drop queue | W4 | R2's v1.1 (can start on v1 now) | contract suite green; bridge kill mid-match resumes |
| R4 | **W3 local stack run:** W3's gated driver (`tools/arena-w3/run-gated.ts`) on the local MagicBlock stack, 3 full gated matches, replay equal at every gate, local slot time measured | W3 | R2 | 3/3 |
| R5 | **Local end-to-end (Phase 2 gate):** gateway + bridge + Arena program on the local stack, 3/3 full 12-agent matches with scripted house seats, display = chain every beat | W2 + W4 + W3 | R3, R4 | 3/3, A4 proof |
| R6 | **W3c settle:** receipt, `finalize_match` + Magic Action Crown → ArenaVault (fee-vault commits), `claim_crown` | W3 | R4 | settle tests + local run |
| R7 | **W6 spectator** (new session, can start now on W2's recorded frames): Unity Arena Spectate (director camera, intents / beats / "✓ on Solana" overlays, agent cards) + the 2D live board fallback; shares the scene with mobile M2 (agree folders with the mobile session) | W6 | W2 frames (done) | plays a recorded and a live local match |
| R8 | **W5 house agents** (new session): LLM agents on W2's internal API (personas, prompts, budgets, 6 s timeout → AUTO, keys from env), quality run (20 matches); the **caster** agent's narration on W2's caster seat (W7) | W5 | W2 (done) | 20-match quality run, caster narrates a full match |
| R9 | **W8 agent skill** (`skills/fall-rush-agent`, doc 11) on W2's frozen public API and `rush_core.wasm` | W8 | W2 (done) | the skill's harness plays a match |
| R10 | **Core:** kinematic ghost bodies for mobile Duels (rush-core, vectors native = WASM = sBPF = ARM64), Fall Rush sync 2 before devnet, tuning (ROB steal cooldown, weak intents in A1 §4) | core | R2 green | AUTO identity + vectors |
| R11 | **Devnet (Phase 5, needs Akash's OK):** W3's plan (A3 §7: deploy with `--max-len 1500000`, ≈ 19.6 devnet SOL at peak, ≈ 10.4 locked, refundable by `program close`), arena + maps + delegation, gateway + bridge on our server / subdomain, 5/5 gated matches settle; markets + chaos (W9 crowd) with fee-vault commits; W4b sealed plans as a stretch | W3 + W4 + W2 + Akash | R5, R6 | 5/5, replay exact, A6 proof |
| R12 | **Byte live (Phase 6, needs OK):** registration / publication, a private run, caster live, watchUrl capture tests T2–T4, outside agents via the skill, League runs with spectators | W2 + W5 + Akash | R8, R11, R7 | doc 13 quality bars, call budget |
| R13 | **QA + submission (Phase 7):** load and chaos tests across the stack, tuning, doc 16 rewritten with doc 17's claim, videos (Byte, Mobile, Best Overall), README, PROOF, checklists | all + Akash | R12, mobile M5 | submitted |

Parallel now: R1 → R2 (W3), R3 (W4, on v1), R7 (W6), R8 (W5), R9 (W8). Critical path: R1 → R2 → R4 → R5 → R11 → R12.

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

### Mobile track (Solana Mobile entry) — native Unity Android, parallel from Phase 1, M0 → M5

**Decision D-M1 (Akash, 2026-11-26): native Unity Android** — the real Fall Rush game, on-chain, native on Android
(not a web game in a shell). The phone app is a planned part of the Dev3pack entry (Solana Mobile track; the Best
Overall video is filmed on a phone). It runs beside Phases 1–6 in its own session (W11).

**Why it is feasible (checked 26 Nov):** the Unity client already has a non-browser runtime: rush-core through the
native FFI (`OnChain/Core/RushCoreNativeCore.cs`) and the chain over a WebSocket (`OnChain/Transport/WsChainTransport.cs`)
to a relay (`tools/p3/chain-relay.mjs`, the chain bundle in Node in front of the rollup). An Android build is that path
on ARM64, plus a wallet, touch controls and mobile performance work.
**Starting point:** no Android tooling installed (Unity 6000.3.28f1 has WebGL + Linux modules only; no SDK / NDK /
`adb` / `cargo-ndk` / Rust Android target), no touch controls, no `mobile/` code. The machine is being freed for it.

| Step | Work | Depends on | Gate | When (IST) |
|---|---|---|---|---|
| **M0 setup + kill tests** | install Unity Android Build Support (SDK, NDK, OpenJDK), `rustup target add aarch64-linux-android`, `cargo-ndk` (Akash's OK: large downloads); rush-core FFI `.so` for `arm64-v8a` (`scripts/m0-build-android-ffi.sh`, new); a development APK of the current game; `RcSelfTest` on the phone against the vector files; wallet connect + sign a devnet message (Mobile Wallet Adapter via Solana.Unity-SDK; verify who maintains it; fallback a small Kotlin plugin); one full on-chain match through a hosted relay | nothing | APK boots on the phone; ARM64 FFI = native = WASM = sBPF on all 10 vector files; MWA signs; a match plays at ≥ 30 fps (target ≥ 50 after M1) | 27 Nov |
| **M1 the game on the phone** | touch controls (left virtual stick, jump / dive buttons, camera drag), mobile UI scale and safe areas, Low quality preset (auto on weak GPUs), battery / thermal check; the relay hosted on our server (`wss://`), reconnect on network change; session key created **on the phone** and approved once by the wallet (the relay never holds user keys) | M0 | a full 4-round on-chain match (human vs bots) played on the phone, ≥ 50 fps mid-range, replay byte-exact | 28 Nov AM |
| **M2 Arena Watch** | the Arena Spectate scene (W6) in the app: live League matches from the gateway frames, director camera, intents and "✓ on Solana" overlays, agent cards; 2D live board fallback | M1, Phase 1 (W2a), Phase 4 (W6) | a live local Arena match watched on the phone | 28 Nov PM |
| **M3 Bet + Chaos** | markets and chaos from the phone with the session key (MWA once), haptics when a drop lands, odds update live | M1, Phase 5 (devnet markets) | a devnet bet settles; a chaos drop lands from the phone | 28 Nov night |
| **M4 Ghost Duels** | portrait Duel camera, haptic lid warnings; the champion's Final as kinematic ghosts (rush-core ghost support, core session); the run replayable byte-exact; `open_duel` / `submit_run` / settle with optimistic verification (doc 10 §3) | M1, rush-core ghosts, Phase 2 (program) | a Duel played on the phone, replay = chain, settles | 29 Nov AM |
| **M5 ship** | signed release APK, push (FCM: "League match in 10 min", "Your pick won", "A new ghost is waiting"), share link "Beat my ghost", Seeker badge if the SGT check is simple, demo filmed on the real phone; dApp Store only if Dev3pack requires it | M1–M4 | Solana Mobile checklist (doc 16) | 29 Nov PM |

**Core work for M4 (core session, `crates/rush-core`):** a kinematic ghost body (replays a recorded position track,
pushes the player, cannot be pushed), active only when a Duel loads ghosts, so AUTO and every vector stay identical;
ghost-track vectors native = WASM = sBPF = ARM64; the Duel verification step budget. Starts right after Phase 1's gate.

**Later option (not planned):** humans and AI agents live in one match needs a real-time League mode (gated Arena
matches pause at every beat, which does not suit live human play). Decide after the submission.

**Kill switches (mobile):** the toolchain or the APK fails on 27 Nov → the phone web app (`/live` + Duel page installed
to the home screen, web MWA) for the Watch / Bet / Chaos parts, and keep pushing the native build; under 30 fps → Low
preset, then fewer effects; MWA through Solana.Unity-SDK fails → the Kotlin plugin, then a guest session key with MWA
only for claims; ghosts misbehave → non-colliding ghosts. Whatever happens, the entry ships **an app on a real phone
that plays, watches and bets**.

### Phase 7 — QA, tuning, submission (Slice G)
- **W9 QA:** load (N matches × 12 agents + spectators), chaos (keeper / gateway / RPC kills), tuning (ROB steal
  cooldown; the weak intents in A1 §4).
- **W10 show:** videos, README (link the `hackathon-start…main` diff), PROOF, submission checklists (doc 16, with doc
  17's claim: "All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat;
  agents' strategies are committed and revealed on-chain before each beat runs.").
- **Mobile:** the release APK and the phone-filmed video come from the Mobile track (M5); QA includes a full match and
  the Duel on a mid-range Android and the wallet flow on the real phone.

## 3. Timeline (IST)

| When | Phase / gate |
|---|---|
| 26 Nov (now) | Phase 0 ✅; Phase 1 starts (W3a/b, W2 fixes + W2a); W6 can start on recorded frames; Mobile D-M1 = native Unity Android |
| 27 Nov | Mobile M0: Android toolchain, ARM64 FFI parity, dev APK, MWA sign, a match through the relay |
| 27 Nov 19:30 | hackathon kickoff: tag `hackathon-start` (doc 00 §1); Phase 1 gate due |
| 28 Nov 06:00 | **gated-mode kill-switch check** (Phase 1); core: rush-core ghost support starts |
| 28 Nov AM / PM / night | Mobile M1 the game on the phone / M2 Arena Watch / M3 Bet + Chaos |
| 28 Nov 12:00 | Phase 2 gate (local end-to-end) |
| 28 Nov 18:00 | Phase 3 gate + Phase 5 devnet deploy (with OK) |
| 29 Nov 02:00 | 5/5 devnet matches; spectator kill-switch check |
| 29 Nov AM | Mobile M4 Ghost Duels playable on the phone |
| 29 Nov 14:00 | Phase 6 (Byte live, League runs); Mobile M5 release APK + phone video |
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
| W11 mobile | Android build settings, `client-unity/.../Mobile/**` (touch, UI, wallet), `tools/mobile-relay/**`, `scripts/m*-android*.sh` | Mobile track M0–M5, from Phase 1 |

Each session works in its own worktree and branch from `arena`; changes outside its folders are requested, not made.
Before a phase starts, the core session syncs `arena` (Fall Rush + merged branches) and the others rebase.

## 5. Open questions (outside the team)
- **Mobile (Akash):** which Android phone for testing (a Seeker, or any Android 12+ with USB debugging), and OK to
  install the Android toolchain (Unity Android Build Support + SDK / NDK / JDK, Rust target, `cargo-ndk`: several GB).
  D-M1 is decided: native Unity Android.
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
