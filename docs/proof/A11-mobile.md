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
| Dev APKs, 170 MB each (libil2cpp.so 229 MB uncompressed; was 109 MB at d1ba14e): **af263dac…** built at 0fbdcbf, **de594882…** built at fd6cd98 | at 0fbdcbf (af263dac…): ARM64 parity 10/10 with the core rebuilt from `arena`. At fd6cd98 (de594882…): device check **9/9 PASS** (boot; CREATE / JOIN hidden; 5 hostile links ignored; clean link routed; parity 10/10 again) | **emulator** | `a11/arm64-parity.txt` (af263dac…), `a11/device-check-dev-emulator.txt` (de594882…) |
| M2 Watch, recorded Final through `serve.mjs` | **PASS** both runs: 797 msgs / 12 beats verified; with a socket drop at 30 s: reconnected (gen 3), 1008 msgs / 15 verified, 0 exceptions (script verdict re-run on the same logs after its parse fix) | **emulator** | `a11/m2-watch-emulator.txt` |
| N1 A/B arm **asis** (window 8, phone fixes off), dev APK 7435ff83… at 6fafd9f | **INVALID: no seat.** The relay connected, the hello v2 and create_session landed, and the phone signed join_lobby; the program refused it with 6025 (the lobby had closed before the join landed, 0.45 s after lobbyOpen, keeper slice mode). input-health: 11,338 ticks, window 8, `humans []`. Inputs: none sent (relay `inputs []`), so there are no AUTO / late numbers | **emulator** | `a11/n1-ab-emulator-20261128.txt` |
| N1 A/B arms **lead13**, **read** and the **M3 crowd** match | **not run**: the validator guard in `local-arena.sh` matched another session's `heavy-lock.sh` waiter (fixed in 0c10f3f). Bet settled / drop landed: not measured; haptics: n/a on the emulator | emulator | same file |
| Device check, dev APK 7435ff83… at 6fafd9f (re-run at f8823b7 with the 45 s poll) | **8/9**: on the first launch after an install, CREATE / JOIN were still shown with no `[mlink]` line in 45 s, while every later launch rewired. Cause: the menu `Rewirer` window is 5 s of wall time, and cold-launch frame stalls (1 % low 0.6 fps) use it up before the hub exists. **Open bug:** count frames and stop once PLAY is rewired (needs a Unity test + rebuild) | **emulator** | `a11/device-check-dev-emulator-6fafd9f.txt` |
| 6025 fixed (7ce5aa5, b3c7c8d, 690b1b9): the keeper held the lobby for humans only in MODE=final, the quick play started a second shared session, and the dev auto-start raced the config | the asis arm now gets a seat: the relay joined slot 0 in 2 s, keeper `humans 1/1`, input-health `humans [0]` | **emulator** | `a11/n1-ab-emulator-20261128b.txt` |
| Device check, dev APK 7939ba5d… at ffe532e | **9/9 PASS**, including the cold first launch (frame-counted rewire, 426a58c) | **emulator** | same file |
| N1 A/B arm **asis** (window 8, phone input fixes off), APK 7939ba5d… | **VALID** (connected, joined, human seat). Chain truth: round 1 **7.2 %** applied (4177/4499 missing), rounds 2–4 no inputs (out of the round). Phone: ok 109, window rejects 13,963 (ahead 9,450 / behind 4,513), 9,039 resent, 4,924 dropped late. Relay: ahead 7,762, identical resends 6,201, unique 3,522. This is the baseline the review predicted (about 4 %) | **emulator** | same file |
| N1 arms **lead13**, **read** and the **M3 crowd** match | **not run**: free disk fell to 14 GB (the stop rule is 15 GB) | — | same file |

## M5: the release APK for app.fallrush.fun (28 Nov, `fin/g3-release`, emulator)
Branch `fin/g3-release` = `arena` + `fin/g2-mobile` (merged, no conflicts). Everything below was run on the **emulator**
(`fra34`, Android 14 arm64). Nothing here was run on a phone.

| Item | Result | Evidence |
|---|---|---|
| Release chain config | `Mobile/Config/chain-devnet-arena.json`: program `7KUt…gwv4`, **arena 1** (PDA `5Daz2f…rNeY`, lead 13), ER `https://devnet-as.magicblock.app` (validator `MAS1…k57`), base `https://api.devnet.solana.com`, relay **`wss://app.fallrush.fun/relay`** (pinned, FIN-07), gateway `wss://app.fallrush.fun`. Not devOnly. The local config is devOnly and stays out of the release | APK `assets/mobile-chain/` holds only this file |
| Watch gateway on app.fallrush.fun | `LiveGuard.CheckGateway` allows exactly `wss://app.fallrush.fun[/]`, `https://app.fallrush.fun/v1/worlds` and `wss://app.fallrush.fun/v1/watch/<world>[?from_beat=n]`. Relay, RPC and config checks are unchanged, so the gateway base is never a relay or an RPC, and every other fallrush.fun URL is still refused | `LiveGuardTests.OnlyTheAppGatewayPathsPassTheWatchCheck` (21 cases), `AppGatewayDoesNotOpenRelayOrRpcPaths` |
| No localhost, no cleartext (S7) | The release build writes `network_security_config.xml` without the loopback domain-config (only `base-config cleartextTrafficPermitted=false`, system CAs) and restores the dev file afterwards. It also leaves out the WebGL-only StreamingAssets (`chain/*.json` with loopback URLs and the live program id, the browser bundle, `rush_core.wasm`). In the APK: 0 × `localhost`, 0 × `127.0.0.1`, 0 × `4yehff…` in the asset JSON | `aapt2 dump xmltree`, `MobileSecurityTests.TheReleaseNetworkPolicyHasNoCleartext` |
| Debug triggers off (S2) | release device check **18/18 PASS**: boot, classic rooms hidden, 5 hostile links ignored, clean watch link routed, 8 debug triggers inert, not debuggable, allowBackup off | `a11/device-check-release-emulator-g3.txt` |
| M4 Duel | Shipped as the FIN-03 fallback, **"Practice Duel: ghost replay, no settlement"**: replay title, share text and missing-ghost message all say so. The on-chain Duel (open / submit / settle through the ER) is not wired: the program's delegate → ER → commit round trip is not proven yet (STATUS row E) | `GhostDuelTests.DuelCopyIsPracticeOnly` |
| Keystore (M-10) | The existing release keystore was used (`~/.config/fall-rush/android/release.keystore` + `release.env`, 0600, made 27 Nov, MD-13; not overwritten). Cert DN `CN=Fall Rush Arena, O=Fall Rush, C=IN`, SHA-256 `70d567e8…76f0d2`. **Akash: back up both files** | apksigner `verify --print-certs` |
| EditMode | **230/230** (Android target), relay node tests ok | `scripts/m1-android-tests.sh` |
| Size (B9) | stripping Low 54,637,876 B → Medium 52,650,916 B (−1.9 MB). Final APK (Medium, WebGL assets left out): see below | `a11/apk-size.txt` |
| Watch → League feed | Hub Watch → "WATCH THE LIVE MATCH" → the 2D board on `app.fallrush.fun`: `watching world w-7dfd…`, beats 166–167, "2 beats verified", link Live, 60 fps. At the time of the run the gateway reported `chain: mock` (the VPS was being switched to devnet) | logcat `[mwatch]`, screenshot |
| PLAY → devnet quick play | PLAY → MWA authorize (fakewallet, cluster devnet) → "Waiting for the next match lobby…". The app reached the relay and the devnet arena, but no lobby opened: no keeper or bridge was running devnet matches on arena 1 yet. **A full devnet match from the phone is not shown yet** | screenshot `[mplay] quick play: whole on-chain match (devnet)` |
| **Published APK** | **51,592,510 B (49 MB), sha256 `2cbaeebfd7fb183dfadbf4d16e4a5faa41ff87122209b613d99148e9a0ee6929`**, signed (cert `70d567e8…`). Copied to `infra/arena/site/dist-apk/fall-rush-arena.apk` + `.sha256` in the main checkout (that folder ignores itself; the APK is never committed). Build the site with `--apk infra/arena/site/dist-apk/fall-rush-arena.apk` | `a11/apk-size.txt` |
| Re-check of the published APK | release check 18/18 PASS again. Watch from the hub button: the League board on app.fallrush.fun, `w-d7dc…` beats 21–22 live, **0 NullReferenceExceptions** (2,436 before the fix). PLAY → MWA → waiting for the devnet lobby (same as above). Still open (cosmetic): while the app waits for a lobby, the BET pill sits over the hub's Watch button | `a11/device-check-release-emulator-g3.txt` |
| Bugs found and fixed in this pass | (1) `MenuScreen.Update` threw a NullReferenceException every frame after the Watch prompt button destroyed itself (`?.` on a destroyed selected object; fixed behind `UNITY_ANDROID`). (2) SIGN OUT sat over the hub's Watch / Settings buttons, so tapping Watch could arm sign-out; moved to bottom-left | rebuild + re-check below |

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

## G4 follow-up (28–29 Nov, `fin/g4-mobile` from `arena` 3707776). Every run below is on the **emulator**
(`fra34`, Android 14 arm64); none is on a phone.

| Item | Result | Where | Evidence |
|---|---|---|---|
| BET pill over the hub's Watch | **fixed**: the pill keeps its match spot and moves below any visible hub-bar button it would cover. On the release APK at devnet PLAY, BET now sits under Watch, not on it | Mac editor + **emulator** | `MobileBetPillLayoutTests` (the old spot overlapped Watch at 2400×1080), `a11/g4-release-play-devnet-emulator.png` |
| New overlap seen (not fixed) | while PLAY waits, the shared `OnChain/Economy/EconomyHud` "chips…" label sits over Watch / Settings. It is shared code: it needs an Android-only guard, then a release rebuild | **emulator** | same screenshot |
| Practice Duel share text | "Beat my ghost — a replay of a recorded run in Fall Rush Arena (practice duel: ghost replay, no settlement): fallrusharena://duel/<id>" | Mac editor | `GhostDuelTests` |
| **Device wallet (MD-24, Akash: "the app says it has no wallet")** | First launch makes a device wallet (Keystore-wrapped Ed25519, never logged), shown on the menu as "Device wallet (devnet test chips) E77C…iYhG". It is the Quick Match authority and fee payer. A wallet app (MWA) is used only after the player links one. The relay's `--fund-from` gas tank pays the first session (capped, off by default, no airdrops). Fresh install with the only wallet app disabled (0 MWA handlers) on the local stack: device wallet ready → gas 0.006 SOL → create_session → lobbyJoined slot 0 → a full 4-round match (RESULT received). After a restart: the same wallet | **emulator** | `a11/g4-device-wallet-emulator.txt`, `a11/g4-device-wallet-menu-emulator.png`; `PhoneWalletTests` (6); relay `G4 gas tank` tests |
| Release APK, devnet PLAY | device wallet `BPJr…GUDa` made at first launch. PLAY → `wallet device-wallet` → relay `wss://app.fallrush.fun/relay` → "This arena is running an AI-agent match. You can watch it, but not join." (devnet arena 1 was gated at the time: B1 behaviour). So a devnet Quick Match with the device wallet is **not shown**. It also needs the VPS relay started with `--fund-from` (MD-24; lead / Akash) | **emulator** | `a11/g4-release-play-devnet-emulator.png` |
| EditMode / relay | **241/241** (Android target); relay node **26/26**; WebGL identity **IDENTICAL** (the script now keeps a guarded block's `#else` branch, which WebGL compiles; it had refused MenuScreen's M5 fix) | Mac | `scripts/m1-android-tests.sh`, `a11/webgl-identity.txt` |
| Dev APKs | bfdaa4a2… at 1ed8593 (A/B) and bf7b814b… at 6a48c87 (device wallet): device check 9/9, ARM64 parity **10/10** after the rush-core rebuild from `arena` | **emulator** | `.mobile-logs/check-dev-20261128-215425.txt` |
| N1 A/B, arms lead13 + read (Arena .so e7b55c39… from `arena` 41fa6b1) | both **VALID** (relay connected + joined, input-health human seat). Round 1 (the only round the phone's Rushling played): asis 7.2 % applied / lead13 **10.5 %** / read **78.2 %**; AUTO (missing ticks) 4177 / **4029** / **982** of ~4500; phone late 4924 / **5252** / **330**. The device-wallet run (read arm) gave 80.7 %, AUTO 709/3670, late 244. Pass bar (≥ 95 %) **not met**: the chain ran at 0.23–0.25× real time on the shared Mac | **emulator** | `a11/n1-ab-emulator-20261128c.txt` |
| Earlier invalid run | the first lead13 try went to devnet: the dev build ships the devnet config, and devnet comes first. Stopped. Local runs now pin `-fallrushPhoneTarget local`, and the crowd test uses the session's target | — | commit 1ed8593 |
| **M3 crowd** (`CROWD=1 match-signed`) | **not run to the end**: the keeper's econ setup needs the pinned RUSH mint keypair (`tools/keeper/.keys/rush-mint.json`, gitignored). Restaging the local stack removed it. Copying it from `~/.config/fall-rush/rush-mint.json` was refused by the permission system, and I did not work around that. The phone connected, created its session and waited for a lobby that never opened. Bet settled / drop landed: **not measured** | **emulator** | `.mobile-logs/m1-signed-local-20261128-235247-*` |
| **Release APK** | **51,603,958 B, sha256 `11695d79ac9a25b8852adbed0575f322649d7f5822325dd65238c98259a8dfe1`**, same keystore (cert `70d567e8…`), built at 72132bd. Release check **18/18 PASS**. Copied to `infra/arena/site/dist-apk/fall-rush-arena.apk` + `.sha256` (replaces `2cbaeebf…`) | **emulator** | `a11/device-check-release-emulator-g4.txt` |

## G5 (29 Nov, `fin/g5-mobile` = `arena` d668664 + this fix). Runs are on the **emulator** only
| Item | Result | Evidence |
|---|---|---|
| Chips over the hub's Watch / Settings | **fixed (phone only)**: while the hub bar is on screen, the shared EconomyHud chips move below it and the BET pill moves below the chips. In a match they stay where they were. EconomyHud has a `#if UNITY_ANDROID` accessor only; WebGL identity is **IDENTICAL**. Seen on the release APK: "⬡ chips…" under Watch, BET under the chips, nothing over the bar | `MobileEconomyChipsLayoutTests` (4; the home spot covers Watch / Settings on all 8 screen sizes), `a11/g5-release-play-devnet-emulator.png` |
| EditMode / relay | **245/245** (Android target), relay node **27/27** | `scripts/m1-android-tests.sh` |
| Release APK | **51,605,790 B, sha256 `5648c13a7903a6d771a62ea71dbef54059377d3cf7c3f265c9253e3e696de7c3`**, same keystore (cert `70d567e8…`), built at cdb8f9b. Release check **18/18 PASS**. Copied to `infra/arena/site/dist-apk/` (replaces `11695d79…`) | `a11/device-check-release-emulator-g5.txt` |
| Devnet PLAY (release APK) | the device wallet signs the hello, but the relay still answers "This arena is running an AI-agent match" for arena 1 (00:32 IST, after the arena split). No session was created and no gas was spent | same screenshot |

## G6 (29 Nov, `fin/g6-mobile` = `arena` 5bbb2db + this work). Emulator only: **not tested on a Seeker or any phone**
| Item | Result | Evidence |
|---|---|---|
| Wallet pick (MD-25) | an installed MWA wallet app is the default and the device wallet is the fallback. Order: the player chose device → device; linked or installed → wallet app; else device. A decline, a failure or no wallet → device, with one plain line. The choice is kept across restarts, and the menu line switches either way | `PhoneWalletTests` (pick table, decline → device + line + remembered, choice persisted, Seeker wording, MWA devnet/identity source check) |
| MWA request | `solana:devnet` (CHAIN_SOLANA_DEVNET); identity "Fall Rush Arena", https://app.fallrush.fun, favicon.png (200 OK); `solana-wallet:` detection through the manifest `<queries>` | `FallRushMwa.java`, `MwaAsksForDevnetAsFallRushArena` |
| Seeker wording | "Seed Vault wallet" only when Build.MODEL is "Seeker" and the manufacturer is "Solana Mobile…" or the brand is "solanamobile" (Solana Mobile docs). Elsewhere it says "wallet app". The emulator reads `seeker: no` | `SeekerWordingOnlyOnASeeker` |
| fakewallet installed → MWA | fresh install, PLAY → 2 × AUTHORIZE in fakewallet → `wallet mwa:` → relay gas 0.006 SOL **to the MWA wallet** → create_session → lobbyJoined slot 0 (local stack) | **emulator**: `a11/g6-wallet-pick-emulator.txt` |
| No wallet app → device wallet | fakewallet disabled (0 MWA handlers; disabled rather than uninstalled, since there is no copy to reinstall), fresh install → device wallet → gas → session → joined | same file |
| Release APK menu (fakewallet on) | "Wallet app · tap to use the device wallet instead"; log `wallet app installed: yes · seeker: no` | `a11/g6-release-menu-emulator.png` |
| Tests | EditMode **249/249** (Android target), relay node 27/27, WebGL identity **IDENTICAL** | — |
| Release APK | **sha256 `2948f0ef146b46c07cded1483ed43f2ea3bf1be050108438ce8c728d1339b96b`**, same keystore (cert `70d567e8…`), built at 6f5bb30. Release check **18/18 PASS**. Copied to `infra/arena/site/dist-apk/` (replaces `5648c13a…`) | `a11/device-check-release-emulator-g6.txt` |
| Not done | no devnet match with a wallet app; no decline tapped in fakewallet (EditMode only); M3 still waits on Akash (RUSH mint key) | — |
