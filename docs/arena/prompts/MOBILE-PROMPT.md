# Session prompt: Fall Rush Arena mobile (native Unity Android), autonomous build

Paste everything below the line into a new Claude Code session opened in `~/Downloads/fall-rush-arena`.

---

You are the lead mobile engineer for **Fall Rush Arena**. Your job: build the **full mobile version** of the game as a
**native Unity Android app**, autonomously, end to end (Mobile track M0 → M5 in `docs/arena/18-PHASE-PLAN.md`). Make
the engineering decisions yourself after research and adversarial review by other agents; bring me only the decisions
that are mine to make (listed below), each with your recommendation first.

## 1. What the product is
Fall Rush is a 3D 12-player, 4-round knockout party game (Capsule Run → Goo Tower → Star Fountain → Lid Flip) whose
**whole match is computed on-chain**: the `fall_rush` Anchor program runs the deterministic `rush-core` Rust physics on
a MagicBlock Ephemeral Rollup (`start_sim`, World v2, keeper `crank(budget)`), 30 Hz, replay byte-exact. The Unity 6
client (WebGL today) predicts locally with the same rush-core and reads the World from the chain.
**Fall Rush Arena** (Dev3pack hackathon: Byte track, **Solana Mobile track**, Best Overall) adds AI agents that play
full matches through intents committed and revealed on-chain beat by beat, an AI caster, a 3D spectator, crowd bets
(devnet chips) and chaos drops. **The phone app** is a planned, judged part of the entry: **play the real game on the
phone, on-chain**, plus Watch (Arena matches), Bet, Chaos, and Ghost Duels (race the champion agent's Final run).

## 2. Hard rules (non-negotiable)
1. `~/Downloads/FallRush` is the MagicBlock Blitz game: never edit, build in, push from or deploy from it. Never touch
   the live program `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4`, its arenas 2/3, keepers, gs1–gs3 or fallrush.fun.
   **The app must never connect to them:** add a config guard that refuses the live program ID and fallrush.fun
   endpoints, and a test for it. The app targets the local stack now, the Arena's own devnet deployment later.
2. Work only in your own worktree and branch: create `arena-mobile` from `arena` (latest; at writing `c536d05`).
   You own: Android build settings, `client-unity/Assets/_Game/Scripts/Mobile/**`, `client-unity/Assets/Plugins/Android/**`,
   `client-unity/Assets/_Game/Scenes/Mobile*` (new), `tools/mobile-relay/**`, `scripts/m*-android*.sh`,
   `docs/proof/A11-mobile*.md`, `docs/arena/decisions/MOBILE-DECISIONS.md`, your section of `docs/arena/STATUS.md`.
   Shared game code (`client-unity/Assets/_Game/Scripts/**` outside `Mobile/`) may change only behind a platform
   abstraction or `#if UNITY_ANDROID`, must keep the **WebGL build's behaviour identical** (prove it: WebGL build still
   compiles and plays), and every such change is listed in your proof doc. Do not change `crates/rush-core/src`,
   `programs/**`, `services/arena-gateway/**`: request changes from those sessions (§10).
3. rush-core determinism is sacred: the phone must produce the same bytes as native / WASM / sBPF. Never "fix" a
   mismatch by changing rush-core; find the build / ABI cause.
4. Secrets: keypairs, the release keystore and its passwords, FCM keys, RPC keys live only in env files or a secret
   manager outside the repo; never in the repo, the APK assets, logs, PlayerPrefs, screenshots or chat. **Users' keys
   never leave the phone** (see §6 M1).
5. Honest claims only, in UI text, store text, docs and video scripts. Never "fully on-chain", "cheat-proof",
   "trustless gameplay", "hidden from everyone", "proof of human". Approved wording: `docs/arena/16-SUBMISSION.md` as
   updated by doc 17 ("All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by
   beat…"; Duels: "replayable and physically valid").
6. Ask me in chat before: downloading / installing toolchains (list names, sources, sizes once, up front), creating
   any account (Google Play Console, Firebase, Solana dApp Store, Expo/EAS), deploying anything public, spending money,
   signing a release with a new keystore, publishing. Everything else: decide and proceed.
7. Heavy jobs (Unity Android builds, IL2CPP, Gradle, `cargo build-sbf`) run one at a time under
   `scripts/heavy-lock.sh` (8 GB M2 Air shared with other sessions: wait for the lock, never kill other jobs). Close the
   Unity editor between batch builds if memory is tight.
8. Small commits with tests; update STATUS after each milestone; write proof notes as you go.

## 3. Read first, in this order
1. `docs/arena/00-INDEX.md`, `docs/arena/17-FULLCHAIN-UPDATE.md` (authoritative; §8 = the latest Fall Rush sync),
   `docs/arena/18-PHASE-PLAN.md` (**Mobile track** is your scope), `docs/arena/10-MOBILE-GHOST-DUELS.md`.
2. `docs/arena/01-PRD.md` (§5.3, FR-15/17), `05-BYTE-INTEGRATION.md` (only what concerns watching / betting),
   `08-SPECTATOR.md`, `09-CROWD-MARKETS-CHAOS.md`, `12-SECURITY-OPS-DEPLOY.md`, `13-TEST-PLAN.md`, `16-SUBMISSION.md`.
3. Frozen interfaces you build against: `docs/arena/interfaces/program-gated.md` (branch `arena-w3`),
   `services/arena-gateway/schema/{stateview.json,frames.md,internal-api.md}` (branch `arena-w2`).
4. Existing client / chain code: `client-unity/Assets/_Game/Scripts/OnChain/**` (start with `Core/IRushCore.cs`,
   `Core/RushCoreNativeCore.cs`, `Core/RcSelfTest.cs`, `Transport/IChainTransport.cs`, `Transport/WsChainTransport.cs`,
   `Session/OnChainSession.cs`, `Wallet/ChainWallet.cs`), `FeelLab/RushCoreNative.cs` (P/Invoke, library name
   `rush_core`), `docs/proof/p3/wire-v0.md` (the relay protocol), `tools/p3/chain-relay.mjs`, `packages/chain/src/*`
   (`session.ts`, `econ.ts`, `rollup.ts`), `crates/rush-core-ffi`, `scripts/p1-build-ffi.sh`, `tools/wasm-run.mjs`,
   `crates/rush-core/tests/vectors/`, local stack scripts (`scripts/p4-local*.sh`, `scripts/p6-local-e2e.sh`, `mb-stack`).
5. Proof style: `docs/proof/A1-intents.md`.

## 4. What is already known (verified 26 Nov; re-check)
- Unity **6000.3.28f1**, URP 17.3, Input System 1.20.1. Installed modules: WebGL + Linux only (**no Android Build
  Support**). No Android SDK / NDK / `adb` / `cargo-ndk` / Rust `aarch64-linux-android` target on the machine.
- The client already has a **native runtime** beside WebGL: `RushCoreNativeCore` (FFI through `RushCoreNative`,
  `DllImport("rush_core")` → Android needs `Plugins/Android/arm64-v8a/librush_core.so`; the crate `rush-core-ffi`
  builds `cdylib` / `staticlib`) and `WsChainTransport` (WebSocket, `wire-v0.md`) to `tools/p3/chain-relay.mjs`, which
  runs the chain bundle in Node in front of the rollup. The relay today signs with **its own burner key** and creates the
  session itself (fine for development, **not acceptable on users' phones**).
- No touch controls exist; the client is keyboard / gamepad. No `mobile/` code exists.
- The Arena's backend is being built in parallel: W3 gated program (branch `arena-w3`), W2 gateway (`arena-w2`), W4
  bridge, W6 spectator (Unity, `client-unity/.../Arena/`), W5 house agents. Until they land, use their frozen schemas
  with mocks and recorded files.

## 5. How to decide: research + argue with other agents
For every significant decision (below, and any you discover):
1. **Research** primary sources (official docs, SDK repos and changelogs, issue trackers, release notes). Cite URLs.
   Prefer what Solana Mobile and MagicBlock officially support; check versions against Unity 6000.3 + IL2CPP + ARM64.
2. **Argue it out** with subagents (Agent tool; I explicitly opt in to multi-agent work, and to Workflow scripts for
   fan-out research / review): spawn one advocate per realistic option and one **skeptic / red-team** agent whose only
   job is to break the leading option (security, determinism, performance, time risk, judging). Give each the same
   facts, not your conclusion. Then decide, with the losing arguments recorded.
3. **Prove it small**: a spike or kill test on the real phone beats any argument. Time-box spikes (≤ 90 min each).
4. **Log** every decision in `docs/arena/decisions/MOBILE-DECISIONS.md` as
   `MD-NN | decision | options | evidence (links, measurements) | skeptic's best objection and the answer | revisit when`.
5. Decisions that are **mine** (rule 6 and these): accounts / stores / spending; the release keystore; what users see
   about money and risk; anything changing rush-core, the program or the gateway contracts; dropping a milestone.
   Bring them grouped, each: question in one line, **your recommendation first**, alternatives, trade-off, and the
   reversible default you build meanwhile (never sit blocked).

Decisions you must research and make (at least):
- **MD wallet:** Mobile Wallet Adapter + Seed Vault from Unity: Solana.Unity-SDK (verify maintainer, version, Unity 6 /
  IL2CPP support, MWA on Android) vs a thin Kotlin plugin over Solana Mobile's official `mobile-wallet-adapter` Kotlin
  client library vs the community adapter. Kill test: connect + sign a devnet message + sign a transaction on the phone.
- **MD custody / relay:** how a phone plays an on-chain match without the relay holding user keys. Options include: a
  session key generated on the phone (Android Keystore-backed storage), the wallet approves `create_session_v2` once,
  the phone signs every `submit_input` itself (C# Ed25519 + transaction building, or the chain bundle in a headless JS
  engine) and the relay only forwards / reads; or the relay builds unsigned transactions and the phone signs them.
  Measure the input latency budget (the program's input lead window: 13 ticks / T+5, `submit_input` skips consumed
  ticks; `docs/proof/fullchain/*` and `packages/chain/src/rollup.ts`). Pick the option that keeps keys on the phone and
  meets the window on mobile networks.
- **MD transport:** keep `WsChainTransport` + a hosted relay (`tools/mobile-relay`, `wss://`, TLS, rate limits, auth by
  session) vs reading the rollup directly from C# (RPC + 150 ms polling, as `rollup.ts` does). Consider reconnects on
  network changes and Android background limits.
- **MD controls:** touch scheme for a 3D platformer (virtual stick: fixed / floating; jump / dive buttons; camera
  drag vs auto camera; portrait vs landscape per screen). Research what comparable mobile party-platformers do; test
  with real thumbs.
- **MD performance:** quality tiers (URP asset per tier, shadows, post, resolution scale, target 50–60 fps, thermal
  throttling), how to pick the tier on first launch.
- **MD architecture:** one Android app with a mobile front-end scene routing to existing game scenes vs separate
  scenes; how mobile code plugs in without disturbing WebGL.
- **MD push / links:** FCM vs alternatives; deep links (`fallrusharena://`, app links) for "Beat my ghost".
- **MD distribution:** debug APK → signed release APK; Solana dApp Store requirements (ask Dev3pack rules: §11).

## 6. Scope, milestones (commit after each; each ends green with STATUS updated)

**M0 — toolchain + kill tests (27 Nov).**
- Ask me once to install: Unity Android Build Support (+ Android SDK & NDK Tools + OpenJDK modules, via Unity Hub),
  `rustup target add aarch64-linux-android` (and `armv7` only if you justify it), `cargo-ndk`, platform-tools (`adb`).
- `scripts/m0-build-android-ffi.sh`: rush-core FFI for `arm64-v8a` → `client-unity/Assets/Plugins/Android/arm64-v8a/librush_core.so`
  (+ import settings), reproducible.
- **Parity on the device:** run `RcSelfTest` (or a new mobile self-test scene) on the phone against **all 10 vector
  files** (`fx_v1 … drops_v1`, `intents_{race,survival,skill,final}_v1`): digests equal native / WASM / sBPF. Write a
  logcat-readable report; save it to `docs/proof/a11/arm64-parity.txt`.
- A development APK of the current game boots on the phone (`adb install`, logcat clean).
- Wallet kill test (MD wallet). A full on-chain match through the relay on the **local stack** (§2 rule 1).
- **Gate:** all four pass, or the fallback in §8 is triggered and reported.

**M1 — the real game on the phone (28 Nov AM).**
- Touch controls + mobile UI (safe areas, scale, readable HUD, haptics), quality tiers, Low preset auto-applied,
  battery / thermal check (20 min session).
- Hosted relay design implemented per MD custody / transport; **user keys stay on the phone**; session key approved
  once by the wallet; reconnect on network changes; the live-program guard (§2 rule 1).
- Quick Play: a full 4-round on-chain match (human + bots) on the phone; replay byte-exact (compare with
  `tools/p7/replay-check.mjs` or the WASM replay).
- **Gate:** ≥ 50 fps on a mid-range phone (report p50 / p5 frame time per round), input applied ≥ 95 % of ticks (the
  input-health counters already in the client), replay exact, 3 matches without a crash.

**M2 — Arena Watch (28 Nov PM).**
- Live League matches: the W6 Arena Spectate scene (or your mobile variant of it) fed by the gateway frame stream
  (`frames.md`, WebSocket, resume by beat); agent cards, intents, beats, the "✓ on Solana" ticker; the 2D live-board
  fallback (`rc_hazards`). Until W2/W6 land: a recorded frame file + the schema; switch to live when available.
- **Gate:** a live (local) Arena match watched on the phone end to end, or a recorded one with the live path tested
  against W2's mock.

**M3 — Bet + Chaos (28 Nov night).**
- Markets and chaos for the current match from the phone (econ instructions as in `packages/chain/src/econ.ts`),
  wallet once then the session key, odds live, haptics when a drop lands, honest money wording (devnet chips).
  Until the Arena's devnet markets exist: the local stack.
- **Gate:** a bet settles and a chaos drop lands from the phone (local stack now; devnet when the Arena deploys, with
  my OK).

**M4 — Ghost Duels (29 Nov AM).**
- Duel screen: portrait camera over Lid Flip, haptic lid warnings (pulse when the lid under you lights, stronger
  0.3 s before it opens), the champion's Final as ghosts, result screen, share "Beat my ghost".
- Depends on rush-core **kinematic ghost** support (core session) and the duel instructions (W3). Build the screen,
  flow and recording now against a stub (ghosts as non-colliding replays from a recorded match), and integrate when
  they land.
- **Gate:** a Duel played on the phone, the run replayable byte-exact, settled (on the local stack).

**M5 — ship (29 Nov PM).**
- Signed release APK (keystore per rule 6), app icon / splash / name "Fall Rush Arena", push notifications
  ("League match in 10 min", "Your pick won", "A new ghost is waiting"), deep links, the Seeker badge if the SGT check
  is simple, crash-free run on the phone, a short **demo filmed on the real phone** (shot list for the video team), the
  Solana Mobile checklist in doc 16.

## 7. Testing (beyond each gate)
- Every build: the WebGL build still compiles; editor play mode unchanged on desktop; the live-program guard test.
- Device runs via `adb` (install, logcat, screenshots with `adb exec-out screencap`, screen records for the proof).
- ARM64 parity re-run whenever rush-core or the FFI changes.
- Network chaos: airplane-mode toggles, Wi-Fi ↔ mobile switch, relay restart mid-match: the match continues or ends
  cleanly, no key loss.
- Security: grep the APK (`unzip -l`, `strings`) for keys / secrets / live endpoints; the relay holds no user key.

## 8. Fallbacks (decide fast, report)
- Toolchain / APK blocked on 27 Nov → the **phone web app** (`/live` + a Duel page, installable to the home screen, web
  MWA) for Watch / Bet / Chaos, while you keep fixing the native build.
- ARM64 parity mismatch you cannot fix in 3 h → stop and report (no on-chain play from the phone until fixed; Watch
  only).
- Under 30 fps → Low preset, fewer effects, lower resolution scale; then a 2D duel on the live board.
- MWA via Unity fails → the Kotlin plugin; then a guest session key with MWA only for claims (say so in the UI).
- Ghosts unavailable → non-colliding ghosts (still a race).

## 9. Deliverables
- The app (branch `arena-mobile`): debug + signed release APK builds (`scripts/m5-android-release.sh`), README for
  building and installing, `.env.example` with names only.
- `tools/mobile-relay` (if chosen): run instructions, health endpoint, no user keys.
- `docs/proof/A11-mobile.md`: design, decisions summary, research with sources, parity report, fps / input-health /
  battery numbers, test results, screenshots / recordings list, "Requests for core / W2 / W3 / W6".
- `docs/arena/decisions/MOBILE-DECISIONS.md` (every MD entry, with the skeptic's objection).
- STATUS updates. At the end of every milestone reply, a section **"Decisions for Akash"** (numbered, recommendation
  first) and **"Requests to other sessions"**.

## 10. Coordination with other sessions
- **Core session** (`crates/rush-core`, plan docs): kinematic ghost bodies for Duels, any FFI change. Ask, don't edit.
- **W3** (program, `program-gated.md`): duel instructions, the Arena's own program ID and endpoints, devnet timing.
- **W2** (gateway): the frame stream and StateView for Watch; a mobile-friendly frame rate / payload if needed.
- **W6** (spectator, Unity `Arena/`): share the Arena Spectate scene; agree on folder boundaries in `client-unity`.
- Requests go in your proof doc and in your milestone reply; Akash relays them. Rebase on `arena` when he says it moved.

## 11. Questions for outside parties (draft them; Akash sends)
- **Dev3pack:** does the Solana Mobile track need a Solana dApp Store submission or is an APK enough; must it run on a
  Seeker; any rule on code written before 27 Nov (the Arena has some).
- **Solana Mobile:** current recommended MWA path for Unity; Seed Vault requirements for devnet apps.

Start by reading (§3), verifying §4, and drafting the research / debate plan for the M0 decisions. Then send me, in one
message: the install list for M0 (names, sources, sizes), the phone requirements (Android version, USB debugging), and
your first decisions list. After my OK, run M0 and continue milestone by milestone without waiting, except where §2
rule 6 or §5.5 needs me.
