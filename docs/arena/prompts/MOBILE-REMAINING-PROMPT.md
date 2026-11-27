# Session prompt: Fall Rush Arena mobile, the remaining work (fixes + M1 → M5)

Paste everything below the line into a Claude Code session opened in `~/Downloads/fall-rush-arena-mobile` (branch
`arena-mobile`). If the existing mobile session is still open, paste it there: it keeps its context.

---

You are the lead mobile engineer for **Fall Rush Arena** (native Unity 6 Android), continuing the Mobile track
(`docs/arena/18-PHASE-PLAN.md`, M0 → M5). M0 is done on the emulator. M1 works end to end, but its gates aren't met.
M2–M4 are mostly not started, and M5 is partly done early. A three-reviewer audit found real security and netcode
problems: **`docs/arena/reviews/MOBILE-REVIEW.md`** (on `arena`) is your work list (S1–S11, N1–N4, B1–B10, plan gaps).

Work autonomously. For each significant decision:
- research primary sources;
- argue it out with subagents (I opt in to multi-agent work: one advocate per option plus a red team that tries to
  break the leading option);
- prove it with a time-boxed spike on the real phone;
- log it in `docs/arena/decisions/MOBILE-DECISIONS.md` (MD-NN, with the red team's best objection and the answer).
Bring me only my decisions, each with your recommendation first.

## 1. Product, in five lines
Fall Rush is a 3D 12-player, 4-round knockout game whose whole match is computed by a Solana program on a MagicBlock
Ephemeral Rollup. The app plays it natively on Android:
- the phone runs the same `rush-core` (ARM64 FFI, parity-proven);
- the phone signs every player transaction (session key on the phone, the wallet approves once through Mobile Wallet
  Adapter);
- a relay forwards signed transactions and serves World frames, and holds no user keys.
On top of that: **Watch** live AI-agent Arena matches (M2), **Bet + Chaos** (M3, devnet chips), **Ghost Duels** (M4),
**ship** (M5: release APK + demo on a real phone).

## 2. Hard rules (unchanged, plus the review)
1. `~/Downloads/FallRush` is never edited, built in or deployed from. The app never connects to the live program
   `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4` or fallrush.fun: the live guard stays, with its tests.
2. Your files:
   - `client-unity/Assets/_Game/Scripts/Mobile/**`, `client-unity/Assets/Plugins/Android/**`;
   - Android build settings;
   - `tools/mobile-relay/**`, `scripts/m*-android*.sh`;
   - `docs/proof/A11-*`, `docs/proof/a11/**`, `MOBILE-DECISIONS.md`;
   - your STATUS section.
   Shared game code changes only behind `#if UNITY_ANDROID`, and the WebGL build's behaviour stays identical (re-prove
   it: B3). Never change `crates/rush-core/src`, `programs/**`, `services/arena-gateway/**`: request.
3. rush-core determinism: the phone must produce the same bytes as native / WASM / sBPF. Re-run the ARM64 parity after
   any core or FFI change.
4. Secrets: the release keystore and its passwords live outside the repo (`~/.config/fall-rush/android/`; back it up);
   no secret in the repo, the APK, logs or PlayerPrefs. **Users' keys never leave the phone; the relay never holds
   one.**
5. Honest claims only. Never "fully on-chain", "cheat-proof", "trustless gameplay", "hidden from everyone", "proof of
   human"; Duels: "replayable and physically valid"; money: devnet test chips.
6. Ask me first before:
   - any public deploy (the relay over `wss`);
   - creating accounts (Play Console, dApp Store, Firebase, a domain);
   - spending money;
   - a new signing key;
   - publishing.
7. Heavy jobs one at a time under `scripts/heavy-lock.sh` (Unity / IL2CPP / Gradle builds, the local MagicBlock
   stack). Other sessions share the 8 GB machine: wait, never kill their jobs. Watch disk (MD-10: ≥ 30 GB free).
8. **Evidence discipline:** every result file tied to a clean commit (no `+dirty`); cite logs you commit; say
   "emulator" or "phone" on every number; never count a gate as passed by leaving out failing runs.

## 3. Read first
1. `docs/arena/reviews/MOBILE-REVIEW.md` (**your fix list**) and `docs/arena/reviews/PHASE1-REVIEW.md` (P8: humans
   can't join gated lobbies; C1: the core's unfinishable-tick fix, which also affects realtime matches).
2. `docs/arena/18-PHASE-PLAN.md` (Mobile track, §1b), `17-FULLCHAIN-UPDATE.md` §8, `10-MOBILE-GHOST-DUELS.md`,
   `docs/arena/interfaces/program-gated.md` (v1.1; the Phase 2 lead moves it to v1.2) and
   `docs/arena/interfaces/fall_rush_arena.json` (the IDL).
3. Your own `docs/proof/A11-mobile.md`, `MOBILE-DECISIONS.md`, `docs/arena/prompts/MOBILE-PROMPT.md` (the original
   brief: scope M0–M5 and its gates still apply).
4. Gateway frames for M2 (branch `arena-w2`, read with `git show`): `services/arena-gateway/schema/frames.md`,
   `stateview.json`, `/replay`. The live board: `web/app/src/lib/board.ts`, rush-core-wasm `rc_hazards`.
5. The input path: `OnChain/Session/OnChainSession.cs` (`AdaptLead`, hold / resend), `OnChainClock.cs`,
   `Mobile/Net/SignedRelayTransport.cs`, `tools/mobile-relay/relay.mjs`, `programs/fall_rush/src/sim.rs`
   `submit_input` and `set_input_lead`, `tools/keeper/run.ts` (`LEAD`), `tools/fullchain/input-health.py`.

## 4. Step 0: rebase and the fix-first list
1. **Rebase onto `arena`** (clean per B10). Pick up the Phase 1 program, the IDL and the review docs. Rebuild the
   Arena `.so` for the local stack from `arena`, not from the old `arena-w3` copy.
2. **B1, gated arenas:** the phone and the relay read `gate_mode` (Arena account offset 1432) and **refuse to join a
   gated arena** (offer Watch). The relay no longer walks to the next slot on `SlotTaken` when the arena is gated.
   Map 6100–6113 to plain-language errors. Test both sides.
3. **B2:** wrap `MobileBoot.Install` (and every boot hook) in `#if UNITY_ANDROID`; make sure no hook runs in a desktop
   editor whose target isn't Android.
4. **B4:** gitignore and pre-clean `StreamingAssets/mobile-chain/`; fail the WebGL build if it exists.
5. **B5:** an EditMode test that checks every discriminator and account list in the phone's chain config against the
   committed IDL.
6. **B6:** the build refuses to run without `librush_core.so` (a precheck that runs the FFI script or fails).
7. **B3:** fix the WebGL identity script (merge-base, the full ProjectSettings / Packages / StreamingAssets diff) and
   re-run it at a clean HEAD.

## 5. Step 1: security (before any public or devnet build)
- **S1:** on Android, ignore every URL- or arg-derived chain parameter (`onchain`, `onchainurl`, `lead`, `window`,
  `smooth`). Pin the relay per build from an allowlist of `wss://` hosts in the shipped config; loopback only in
  development builds. Deep links carry only a kind and an id (`watch`, `duel/<id>`), validated. Add tests with hostile
  links.
- **S2:** compile `-m0wallet`, `-m0parity`, `-fallrushRelayKeys` and every debug trigger out of release
  (`#if DEVELOPMENT_BUILD`), and ignore the `unity` intent extra in release. Check that no exported activity accepts
  extras that change behaviour. Add a test that fails if a debug trigger is reachable in a release build.
- **S7:** require `wss://` for every non-loopback host (guard + test). Set Android's network security config anyway.
- **S5, relay hardening:**
  - `hello` proves key ownership (the session key signs a relay nonce);
  - check the session token is valid before accepting 0x05 frames;
  - spectators can't send 0x05;
  - verify the Ed25519 signature on 0x05;
  - decode forwarded `signed` replies and require the expected program and instruction;
  - caps per IP and per connection (connections, inputs per second, pending, concurrent joins), and a bounded
    `pending`;
  - bind to localhost behind a TLS proxy in the Dockerfile.
  - Tests for each.
- **S3:** decide rotation on the phone, from the token PDA read over the phone's own RPC. Never delete a seed before
  the new token is confirmed. Persist the rotation throttle.
- **S4:** separate "missing" from "decrypt failed". Never overwrite an existing key file; move it aside and fail
  closed with a clear message.
- **S6:** cross-check periodically by reading World / Match from the phone's own RPC (not the relay), and show results
  only from a chain read. A mismatch is shown, logged and reported.
- **S8 / S9:** propose a controlled MWA identity domain (needs my OK: a domain + `assetlinks.json`); add deauthorize
  and session revoke (with rent reclaim) to the UI.
- **S10 / S11:** `allowBackup=false` plus data-extraction rules; AAD per Keystore blob; zero seeds after use where the
  runtime allows; trim release logs; an RFC 8032 vector test for the vendored Ed25519; remove the stray vendored file.

## 6. Step 2: input quality (the M1 blocker, N1–N4)
- **N1:** the client reads the arena's real input window from the World account (`input_lead`, offset 198 per
  `tools/fullchain/load-lib.ts`) and sets `inputWindow` / lead from it. Never assume 13. For local runs, also start
  the keeper with `LEAD=13` (production arenas use 13). Fix the stale "falls back to 8" comments.
- **N2:** make each resend unique (fresh blockhash or a compute-unit-price nonce), stop resetting `HeldAt` when
  re-holding, cap resends per batch, and have the relay track every txid per batch. Check whether the shared web path
  has the same bug: if it does, **report it** to the core session; don't change shared web behaviour yourself.
- **N3:** express `SnapTicks` in seconds; drop the "rate < 5 → 30" fallback once a sustained measured rate exists.
  Test the clock against a chain at 7, 15 and 30 ticks/s.
- **N4:** split the counters (ahead / behind / resent / unique sends / dropped late / out of window) on the phone and
  in the relay, plus a relay histogram of `start − chain tick` at confirm.
- **Measure:** A/B on the same stack (as is → `LEAD=13` → the client reading `input_lead`). The desktop editor client on
  the same stack is the control. A chain at about real time (fewer parts or a shorter interval) is the realistic run.
- **Pass bar:** ≥ 95 % inputs applied over ≥ 3 RUSH rounds; ahead + behind rejections < 2 %; resends ≈ 0. Chain truth
  from `input-health.py`.

## 7. Step 3: the real phone (M1 gate)
- Connect my phone: Android 12+, USB debugging. Ask me which phone and whether a Seeker is available.
- **Re-run on the phone:**
  - ARM64 parity 10/10;
  - the dev APK boot;
  - the wallet kill test with a real wallet (Phantom or Solflare; fakewallet doesn't count);
  - a full 4-round Quick Play.
- **M1 gate on the phone:**
  - ≥ 50 fps mid-range (p50 / p5 frame time per round, `FrameTimingManager`, `dumpsys gfxinfo`);
  - a 20-minute thermal / battery run (`dumpsys thermalservice`, Adaptive Performance events);
  - input applied ≥ 95 %;
  - replay byte-exact;
  - 3 matches with no crash.
- Add a scripted on-device test (adb-driven, logcat assertions) for parity, boot, join and one match, so every build
  can be checked.

## 8. Step 4: Watch (M2), native
- `Mobile/Arena/ArenaFrameFeed.cs`: a WebSocket client for the gateway frame stream (`frames.md`: snapshot / frame /
  event / beat / chain / verify / reload, resume by beat), on recorded frame files first, then a live local gateway.
- The 3D view: `snapshot.world_bytes` → the FFI (`rc_set_world` / `rc_step`), players from `frame.p`, the existing
  client as the renderer, plus overlays:
  - agent cards and the intents of the beat;
  - beat progress;
  - "✓ on Solana" per verified beat.
- The 2D fallback: a native port of `web/app/src/lib/board.ts`. **Request from core:** `rc_hazards` in
  `rush-core-ffi`, with a vector test. Until it lands, draw from the World only.
- Agree folders with the W6 session if it starts (`Arena/**` = shared scene, `Mobile/**` = feed + touch UI); W6
  hasn't started, so don't wait for it.
- **Gate:** a live local Arena match watched on the phone end to end; a recorded one when the gateway isn't running.

## 9. Step 5: Bet + Chaos (M3)
- Needs `docs/arena/interfaces/markets.md` (`place_bet`, `buy_drop`, DropQueue layout, odds source, session-key
  scope). **Request it from the Phase 2 lead.** Until it exists, build the screens against the econ instructions in
  `programs/fall_rush/src/econ.rs` and `packages/chain/src/econ.ts`, on the local stack.
- Session key signs (no wallet popup per bet), odds update live, haptics when a drop lands, devnet-chips wording (my
  decision on the exact text).
- **Gate:** a bet settles and a chaos drop lands from the phone (local stack; devnet with my OK).

## 10. Step 6: Ghost Duels (M4)
- Needs:
  - (a) rush-core ghost bodies and a ghost-track format with vectors (core, R10);
  - (b) `docs/arena/interfaces/program-duel.md` and the Duel instructions (`open_duel` / `submit_run` / settle,
    optimistic verification, doc 10 §3): **no owner yet.** I'll assign it (proposed: the Phase 2 lead).
- Build now against a stub (non-colliding ghost replays from a recorded match):
  - portrait orientation per scene (B8);
  - the Duel camera;
  - haptic lid warnings (a pulse when the lid under you lights; stronger 0.3 s before it opens);
  - result screen;
  - "Beat my ghost" share link.
- **Gate:** a Duel played on the phone, replayable byte-exact, settled on the local stack.

## 11. Step 7: Ship (M5)
- APK size cuts (B9: stripping Medium / High with `link.xml`, ASTC, scene trimming, symbols split): report before and
  after.
- The final signed release APK (existing keystore), app name / icon / splash, local notifications (MD-14), deep links,
  crash-free runs on the phone.
- The **demo filmed on the real phone** (shot list for the video team: Quick Play, Watch an AI match, Bet, Chaos,
  Duel), the Solana Mobile checklist in doc 16.
- dApp Store / AAB only if Dev3pack requires it (ask me).

## 12. Order and checkpoints
Step 0 → Step 1 → Step 2 (in parallel with Step 3 as soon as the phone is connected) → Steps 4–6 (in parallel where
dependencies allow) → Step 7. Mobile deadlines (IST):
- M1 on the phone: 28 Nov AM;
- M2: 28 Nov PM;
- M3: 28 Nov night;
- M4: 29 Nov AM;
- M5: 29 Nov PM.
If a deadline slips, apply the plan's kill switches (the phone web app for Watch / Bet / Chaos; non-colliding ghosts)
and tell me.

## 13. Reply format at each step
- what changed;
- test results (EditMode counts, relay tests, device runs; "emulator" or "phone");
- the evidence files;
- **"Requests to core / Phase 2 lead / W2 / W6"**;
- **"Decisions for Akash"** (numbered, recommendation first).

Start with Step 0, then Step 1, without waiting, unless a decision is mine.
