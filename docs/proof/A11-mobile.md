# A11: Fall Rush Arena on Android (native Unity), proof

**Branch** `arena-mobile` · **Owner** mobile session · **Decisions** `docs/arena/decisions/MOBILE-DECISIONS.md`
**Status** M0 done (27 Nov): every gate passed on the emulator; the real-phone re-run is pending (no phone connected). Every claim below names the file or log that shows it; nothing here is from a phone
yet unless it says "phone" (the test phone is not connected; runs are on the `fra34` emulator: Android 14, arm64-v8a,
Apple M2 host).

## M0: toolchain, native core, dev APK, guard, local match

| Gate | Result | Evidence |
|---|---|---|
| Toolchain | Unity 6000.3.28f1 Android module (SDK 34–37, NDK r27c, OpenJDK), Gradle 9.3.1 / AGP 9.1.1, emulator + `fra34` AVD (Play Store image) | `scripts/m0-android-device.sh` header |
| `librush_core.so` (arm64-v8a) | built by `scripts/m0-build-android-ffi.sh`, stripped 607 KB, 32 `rc*` exports, sha256 in the parity file | `docs/proof/a11/arm64-parity.txt` |
| **ARM64 parity** | **PASS 10/10 vector files, every case** (collide 4000, drops 48, fx 10000, hazard 6000, motor 2000, world 64, intents × 4 × 8), digests = the native headers, 3.6 s on the emulator | `docs/proof/a11/arm64-parity.txt` |
| Dev APK | IL2CPP Release C++ (MD-10), ARM64 only, minSdk 26, target 36, 109 MB, boots to the menu | `[mbuild] result android-dev Succeeded`, emulator logcat |
| Live guard (MD-09) | the phone refuses any target but `emu`/`local`, any `fallrush.fun` endpoint, any chain config naming the live program; the relay refuses the same configs (exit 3) | `Mobile/Tests/LiveGuardTests.cs`, `tools/mobile-relay/relay.test.mjs` |
| WebGL unchanged | the shared files are identical to `arena` once the Android-only blocks are removed | `docs/proof/a11/webgl-identity.txt`, `scripts/m0-android-webgl-identity.sh` |
| **Wallet kill test (MWA)** | **PASS 4/4** with Solana Mobile's fakewallet (v2.2.1) on the emulator: authorize (devnet identity), signMessage verified on the phone, reauthorize with the Keystore-held token, signTransaction of the phone's own create_session_v2 (wallet + session signatures both verify; not sent). A real wallet (Phantom / Solflare) on the phone is still to do | `docs/proof/a11/wallet-kill-test.txt`, `scripts/m0-android-wallet.sh` |
| Local on-chain match through the relay | **done**: a full Final with the Arena program (`7KUt…gwv4`, built from `arena-w3`) on the local MagicBlock stack, joined from the emulator over `adb reverse`; the phone received the result (champion 8). Inputs mostly late (emulator at 15–20 fps beside the validator stack) | `docs/proof/a11/m0-local-match.txt` |

### Emulator notes (MD-11)
The emulator's Vulkan path spins the graphics thread before the first scene, so the device scripts pass `-force-gles`
on `emulator-*` serials only. Rendering and fps numbers from the emulator are not M1 evidence.

## Shared game code changed by the mobile track (all behind `#if UNITY_ANDROID` / `UNITY_ANDROID || UNITY_EDITOR`)

| File | Change | WebGL |
|---|---|---|
| `Client/Platform/VirtualPad.cs` (new) | static touch-input hook (stick, jump / dive, look) | not compiled |
| `Client/PlayerInputSampler.cs` | merges `VirtualPad` into the sampled input | identical |
| `Client/FollowCamera.cs` | touch look drag → orbit axes (mouse sensitivity / invert) | identical |
| `OnChain/Transport/ChainConfig.cs` | `ConnectGuard`, `TransportFactory`, `PhoneConfig` (S1: no chain settings from links), input hooks (MD-19) | identical |
| `OnChain/Session/OnChainSession.cs` | fail-closed guard before connect; the phone's transport (MD-04); the phone's input rules N1–N4 (MD-19) | identical |
| `OnChain/Session/OnChainClock.cs` | the phone's clock: snap in seconds, stall-aware rate, gated restart (MD-19) | identical |
| `Client/MenuScreen.cs` | "TAP TO PLAY"; the dev wallet line names the phone's wallet app | identical |
| `Client/UiKit.cs` | keyboard hints hidden on Android | identical |

## M1 (started): keys on the phone (MD-04)
- `Mobile/Chain/PhoneTx.cs` builds `submit_input`, `join_lobby`, `create_session_v2`, `revoke_session_v2` from the
  phone's config; byte-equal to `packages/chain` + web3.js 1.99.0 (`Mobile/Tests/PhoneTxTests.cs`).
- `tools/mobile-relay/relay.mjs`: the relay holds no player keys (MD-04); skeptic review applied (MD-04 notes).
- **A full Final on the local stack with every player transaction signed on the phone:** create_session_v2
  (dev wallet + session key), join_lobby, submit_input all accepted on chain; result received (champion 2). 28 % of
  inputs applied with the emulator at 2–6 fps; the M1 numbers need the phone. `docs/proof/a11/m1-local-signed-match.txt`
- Touch controls, quality tiers, 60 fps cap: code in, numbers come from the phone.

## Review fixes (MOBILE-REVIEW, 27–28 Nov)
| Step | Result | Where | Evidence |
|---|---|---|---|
| Step 0 (B1–B6) | done; the Arena .so rebuilt from `arena` (sha fb258b65…) | Mac | MD-15…MD-18, commit f8e4de2 |
| Step 1 security (S1–S11) + red-team round (A1–A7) | done; EditMode 125/125 | Mac editor | commits f8e4de2, 115252d |
| Step 2 input (N1–N4) + red-team round | in code; EditMode 141/141 (Android target); clock stall sim | Mac editor | MD-19, f6ec1a2, `a11/clock-stall-sim.cs` |
| WebGL identity (B3) | IDENTICAL, 17 checks, clean HEAD | Mac | `a11/webgl-identity.txt` |
| Dev APK at d1ba14e (sha 10c20dd1…) | ARM64 parity 10/10 files in full; boot; 5 hostile links ignored; clean link routed | **emulator** | `a11/arm64-parity.txt`, `a11/device-check-dev-emulator.txt` |
| Branch `fin/g-mobile` (from `arena` ea70dc3), 28 Nov | EditMode **175/175** (Android target) + relay node 23/23; four new bugs found on the emulator, each fixed with a test that failed first (169/172, then 174/175 before) | Mac editor | commits 9a6a7d7, 1355de2, 851b12c, + the quick-play hook commit |
| Dev APK at fd6cd98 (sha de594882…, **170 MB**; libil2cpp.so 229 MB uncompressed, was 109 MB APK at d1ba14e) | ARM64 parity 10/10 (core rebuilt from `arena`); boot; CREATE / JOIN hidden; 5 hostile links ignored; clean link routed: **9/9 PASS** | **emulator** | `a11/arm64-parity.txt`, `a11/device-check-dev-emulator.txt` |
| M2 Watch, recorded Final through `serve.mjs` | **PASS** both runs: 797 msgs / 12 beats verified; with a socket drop at 30 s: reconnected (gen 3), 1008 msgs / 15 verified, 0 exceptions (script verdict re-run on the same logs after its parse fix) | **emulator** | `a11/m2-watch-emulator.txt` |
| N1 A/B + M3 crowd match on the local stack | **not measured**: every phone-signed run since f8e4de2 was refused by the phone itself (the guard bug, 9a6a7d7), then the quick-play hook raced the config (fixed in code, needs a rebuild + rerun); stopped to free the lock for R5 | emulator | `.mobile-logs/m1-signed-local-*` |

## M5 pieces done early (27 Nov, emulator)
| Item | Result | Evidence |
|---|---|---|
| Signed release APK | 52 MB, apksigner verifies (cert SHA-256 70d567…f0d2), boots at 60 fps; key never in the repo or logs (MD-13) | `scripts/m5-android-release.sh` |
| Deep links | `fallrusharena://watch` → in-app on-chain spectate; `fallrusharena://duel/<id>` kept for M4 | logcat `[mlink]`, `MobileDeepLinkTests` |
| Local notifications | posted on the `fallrush` channel (MD-14) | `dumpsys notification` |
| Touch controls | stick visible at rest and in use (3.9 m/s run), JUMP / DIVE with outlines; menu "TAP TO PLAY", no key hints | emulator screenshots |
| Haptics | API in (drop landed, warning, big moments); wired when M3 / M4 land | `MobileHaptics.cs` |

## Decisions for Akash
- Back up `~/.config/fall-rush/android/` (the release keystore + its passwords).
- Hosting the relay (wss) when the Arena devnet deployment exists (a public deploy).
- Money wording for M3 bet screens (devnet test chips) before they ship.

## Requests to other sessions
- **W3 / W4:** the Arena market + Chaos Drop instruction interface for M3 (the phone builds and signs them, MD-04).
- **Core session:** rush-core ghost support (M4 Ghost Duels, R10).
- **PLAN GAP (Akash): the Duel program instructions** (`open_duel` / `submit_run` / settle with optimistic
  verification, doc 10 §3) are named under M4 but no R step or session owns them. Without them a Duel cannot settle
  on chain even once ghosts land. Proposed: W3 (program owner), after R2.
- **W6:** the Arena Spectate scene for M2 (the phone already spectates in-app through the relay).
- **PLAN GAP (Akash): W6 has not started** (R7 says it can start now, on recorded frames). Its 2D live board is the
  same fallback the phone needs for M2: one owner, please (W6 builds it, the phone embeds it).
- **W3:** commit the keeper's program switch (the staged keeper copy swaps the id by text today, MD-12); keep
  `docs/arena/interfaces/fall_rush_arena.json` current (the phone and relay read the arena IDL layout through it).
