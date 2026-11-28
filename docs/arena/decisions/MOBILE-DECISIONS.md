# Mobile decisions (W11, branch `arena-mobile`)

Format: **MD-NN | decision | options | evidence | skeptic's best objection → answer | revisit when.**
Status: `OPEN` (debate planned) · `DECIDED` · `PROVISIONAL` (reversible default while waiting).

## Process (every MD)
1. Primary sources (official docs, SDK repos, changelogs, issues), checked against Unity 6000.3.28f1 + IL2CPP + ARM64.
2. One advocate agent per realistic option + one red-team agent (security, determinism, perf, time, judging);
   all get the same fact sheet, not the lead's conclusion.
3. A spike or kill test on the real phone (≤ 90 min) decides over arguments.
4. Logged here, losing arguments included.

## Facts verified 2026-11-26
- Unity 6000.3.28f1: modules Mac / WebGL / Linux only. No Android SDK / NDK / adb / cargo-ndk; rustup targets:
  aarch64-apple-darwin, wasm32-unknown-unknown, wasm32v1-none. System Java 22 (Unity needs its own JDK 17).
- Disk free 42 GB; RAM 8 GB (shared with W2 / W3 sessions, heavy-lock applies).
- Unity 6000.x Android deps: NDK r27c (27.2.12479018), JDK 17, build-tools 36
  (https://docs.unity.com/en-us/engine/6000.3/manual/platform-specific/android/getting-started/sdksetup/supported-dependency-versions.md).
- Solana Mobile's Unity page points to Solana.Unity-SDK (magicblock-labs) and says it is community-maintained, not
  official (https://docs.solanamobile.com/get-started/unity/overview). Official MWA clients: Kotlin, React Native, web
  (https://github.com/solana-mobile/mobile-wallet-adapter).
- `RcSelfTest` covers 6 golden files (200-case subset); the M0 gate needs all 10 `.bin` vector files → extend
  (Mobile-owned self-test scene, no change to the shared one).
- `create_session_v2` (session-keys 3.1.1) needs 3 signers: session_signer, fee_payer, authority
  (packages/chain/src/session.ts). → the phone can partially sign as session_signer and the wallet adds
  authority + fee_payer through MWA `signTransactions`. To verify: wallets accept partially signed txs.
- Input timing: lead T+5, window 13 ticks (ChainConfig.ApplyRollupDefaults). At 30 Hz, a batch stamped T+5 has
  ~167 ms to land before its first tick is stepped; up to ~433 ms for the last tick in the window.

## Open decisions (M0)

| MD | Question | Options | Kill test / measurement |
|---|---|---|---|
| MD-01 wallet | MWA + Seed Vault from Unity | (a) Solana.Unity-SDK `SolanaMobileWalletAdapter` · (b) thin Kotlin `.aar` over the official `mobile-wallet-adapter` clientlib-ktx, called via AndroidJavaObject · (c) other community adapters | connect + signMessage + signTransactions (partially signed) on the phone, IL2CPP release build |
| MD-02 custody | how the phone plays without the relay holding keys | (a) session key made on the phone (Android Keystore-wrapped), wallet approves create_session_v2 once, the phone signs every submit_input (C# Ed25519 + tx build) · (b) relay builds unsigned txs, phone signs · (c) chain bundle in an embedded JS engine on the phone | signed submit_input accepted on the local ER; sign + send time p50/p95 on the phone; % ticks applied |
| MD-03 transport | relay vs direct | (a) WsChainTransport + hosted `tools/mobile-relay` (forwards signed txs, serves World frames; wss, TLS, rate limit, no keys) · (b) C# talks to ER RPC directly (sendTransaction + 150 ms getAccountInfo polling) | RTT and stale-World rate on Wi-Fi vs 4G/5G; reconnect after network switch |
| MD-04 controls | touch scheme | floating vs fixed stick; jump / dive buttons; camera drag vs auto camera; landscape for matches, portrait for Duel | thumb test on the phone, input-health counters |
| MD-05 perf | quality tiers | URP asset per tier; tier from a GPU allowlist vs a 3 s first-launch benchmark; Adaptive Performance (thermal) | p50 / p5 frame time per round, 20 min thermal run |
| MD-06 architecture | how mobile plugs in | mobile front-end scene routing to the existing game scenes vs separate Mobile* game scenes; `#if UNITY_ANDROID` + platform interfaces only | WebGL build still compiles and plays |
| MD-07 push / links | | FCM vs none (local notifications) vs a poll; custom scheme `fallrusharena://` vs verified App Links | needs an account → Samya |
| MD-08 distribution | | debug APK → signed release APK; dApp Store only if Dev3pack requires it | Dev3pack answer |
| MD-09 live guard | refuse the live program + fallrush.fun | config guard in ChainConfig path for Android + an EditMode test | test fails if the guard is removed |

## Research notes (2026-11-26)

### MD-02 / MD-03 research (agent report, repo file:line references checked by the lead)
- A human player sends: `create_session_v2` (base layer; signers session_signer + fee_payer + authority; the wallet
  pays rent + 0.002 SOL top-up), then on the ER `join_lobby` and `submit_input` (10/s), both signed **and fee-paid by
  the session key** (rollup.ts:242-251, 796). → the phone must sign join_lobby too; the relay cannot.
- ER base fee is 0 (https://docs.magicblock.gg/pages/overview/additional-information/pricing); unverified whether a
  0-lamport fee payer is accepted → keep the top-up.
- The slot's input buffer is owned by the joining signer (rollup.ts:672-678): losing the session key mid-match loses
  the slot → persist the key (Keystore-wrapped), not memory-only.
- ER hosts: devnet-as Singapore, devnet-eu Frankfurt, devnet-us New York (Latitude.sh). Mac → devnet-as TCP RTT 127 ms.
  A relay co-located with the ER adds ~1-5 ms: latency does not decide relay vs direct.
- Lead: T+5 plus adaptive extra (+2 start, cap +4 → ≤ T+9) (OnChainSession.cs:159, 791-823).
- Ed25519: Chaos.NaCl (managed, IL2CPP-safe; Solana.Unity-Core uses it). Avoid BouncyCastle (IL2CPP clash,
  https://github.com/magicblock-labs/Solana.Unity-SDK/issues/257). Legacy tx serializer ≈ 150 lines; submit_input ≈ 294 B.
- `WsChainTransport` has no silence watchdog and the client has no `OnApplicationPause` handling
  (WsChainTransport.cs:59-88, 215-220) → Mobile transport needs: no frame 1.5 s → abort + reconnect; resume after
  > 2 s pause → reconnect. The relay's join state is per process (chain-relay.mjs:128-158) → mobile-relay keys it by
  session pubkey.
- `androidx.security:security-crypto` (EncryptedSharedPreferences) deprecated since 1.1.0-alpha07, Apr 2025
  (https://developer.android.com/jetpack/androidx/releases/security) → own ~40-line Java plugin: AES-256-GCM key in
  AndroidKeyStore wraps the 32-byte seed; file under persistentDataPath; on decrypt failure make a new key (one more
  wallet approval).
- Leading option: (a) phone signs everything; key-less hosted mobile-relay next to the ER forwards signed raw txs,
  streams Worlds, pushes the ER blockhash and does join's reads. Spike measurements: sign+serialize p50/p99 on device;
  % own ticks applied over 3 min on cellular via the relay; Wi-Fi→cellular recovery time (< 3 s, same slot).

### MD-01 advocate (b): Kotlin bridge over the official clientlib-ktx
- `com.solanamobile:mobile-wallet-adapter-clientlib-ktx` latest 2.2.1 (9 Nov 2026) needs `minCompileSdk=37` and
  kotlin-stdlib 2.4.21 → **pin 2.1.1** (MWA 2.0, kotlin-stdlib 2.2.21, activity-ktx 1.13 / core-ktx 1.18 need
  compileSdk 36, AGP ≥ 8.9.1). Unity 6000.3.26f1+ = Gradle 9.3.1 / AGP 9.1.1
  (https://docs.unity.com/en-us/engine/6000.3/manual/platform-specific/android/introducing/gradle-overview/version-compatibility);
  .kt sources under Assets compile (https://docs.unity3d.com/Manual/AndroidJavaSourcePlugins.html).
- `ActivityResultSender(ComponentActivity)` must be created in onCreate → subclass `UnityPlayerGameActivity`
  (GameActivity → AppCompatActivity → ComponentActivity) and point the manifest at it.
- Partial signatures: the spec is silent; wallets (Seed Vault, Solflare, Phantom) rewrite ComputeBudget price in
  signTransactions but reportedly **not** for already partially-signed txs; Seed Vault can exempt an identity URI
  (https://github.com/solana-mobile/mobile-wallet-adapter/issues/1459). `sign_transactions` is deprecated-optional
  in MWA 2.0; docs recommend signAndSendTransactions. Unverified for our create_session_v2 → kill test checks message
  bytes unchanged and devnet confirmation on Seed Vault + Phantom.
- Risks: Gradle/Kotlin rejects the dep; sender lifecycle in the GameActivity subclass; wallet rewrites the tx
  (fallback order: wallet signs first, session_signer last, only valid if the message is unchanged).

### MD-01 advocate (a): Solana.Unity-SDK
- Latest tag v1.2.9 (2025-09-10); `main` = 1.3.0 untagged at `bd0d30f` (PR #289 "feat/mwa-v2", 2026-06-17); no commits
  since; PR #292 (Android 13+ fix) open since 2026-09-27 (https://github.com/magicblock-labs/Solana.Unity-SDK).
- Open Unity 6 build issues: IL2CPP can't resolve BouncyCastle.Cryptography (#257), duplicate androidx classes (#247);
  `main` adds an AndroidGradleAutoConfig that rewrites mainTemplate.gradle (unverified on 6000.3).
- ~32 MB repo, bundled DLLs (BouncyCastle 4.7 MB, Chaos.NaCl, websocket-sharp, NativeWebSocket, Avro, …); deps
  newtonsoft-json, textmeshpro 3.0.6.
- MWA auth_token cached in **PlayerPrefs** by default (swappable via IMwaAuthCache) — conflicts with rule 4.
- Partial-sign catch: `WalletBase.SignTransaction` appends a zero placeholder at the END of the signature list and
  `Serialize()` writes list order → wrong order unless the wallet placeholder is inserted first.
- Its SessionKeys DLL covers gum v1 only (we write create_session_v2 ourselves either way).
- Value kept regardless of MD-01: Chaos.NaCl (managed Ed25519) is the signing library of choice.

## Decisions after the debate (2026-11-26, PROVISIONAL until the phone kill tests)

**MD-01 | wallet = thin Kotlin bridge over official clientlib-ktx 2.1.1 (pinned) + a UnityPlayerGameActivity subclass;
Chaos.NaCl for Ed25519 | options: Solana.Unity-SDK (rejected for now), Kotlin bridge, other community adapters |
evidence: advocate reports above | skeptic's best objection: `solana:signTransactions` is deprecated-optional in MWA 2.0
and Seed Vault may rewrite fees, invalidating the phone's pre-signature (spec; mwa #1459) → answer: kill test step 1 =
`get_capabilities` on Seed Vault / Phantom / Solflare, then signTransactions on a phone-pre-signed create_session_v2,
compare message bytes, confirm on devnet; fallbacks: compute-budget ixs pre-set; Phantom/Solflare for the demo; last
resort a program-side signMessage delegation (needs W3, Akash's call) | revisit: kill test result; Gradle failure →
Java bridge on non-ktx clientlib; both fail → Solana.Unity-SDK pinned `bd0d30f` with link.xml + own auth cache.**

**MD-02 | custody = session key generated on the phone (Chaos.NaCl), seed wrapped by AndroidKeyStore AES-GCM
(FallRushKeystore.java); the phone signs join_lobby + submit_input; the wallet signs create_session_v2 once; the
relay never holds a user key | options: phone signs (chosen), relay builds unsigned txs, JS bundle on the phone |
skeptic objections: (a) fee_payer = wallet → empty judge wallets fail simulation → answer: a **sponsor fee payer**
(the relay's own devnet key, never a user key) pays rent + top-up; signing order phone → relay → wallet;
(b) join/slot logic lives in the JS bundle (rollup.ts:676-718) and the program checks token authority == wallet
(lib.rs:544-570) → answer: the relay computes the slot from its reads and hands the phone an unsigned join message
that the phone checks and signs | revisit: a wallet that refuses partially-signed txs.**

**MD-03 | transport = WsChainTransport (+ 1.5 s silence watchdog, reconnect on resume) to a key-less
`tools/mobile-relay` next to the ER, PLUS the phone sends every signed tx directly to the ER as well (dedup by
signature), fetches the ER blockhash itself and spot-checks the World tick against the ER every 2 s | options: relay
(chosen), direct-only | skeptic: a malicious relay can grief (drop, delay, stale blockhash, late Worlds) but not
forge → answer: the dual send + own blockhash + World spot-check make the relay optional; test with a relay flag
dropping 30 % / stale blockhash, applied ticks ≥ 95 % | revisit: cellular measurements.**

**M0 test-plan change (skeptic #2):** MWA chains are mainnet / testnet / devnet only, and wallets simulate on their
own RPC → the **wallet kill test runs on devnet** (create_session_v2 with target_program = the Memo program, so it
touches no Fall Rush program, live or Arena). The **local-stack match** uses an on-phone dev authority key (local
validator only; keys still never leave the phone) or the Solana Mobile mock wallet. Never the `devnet-*` configs in
StreamingAssets/chain: they point at the live program.

## Changes found while building (2026-11-27)

| MD | decision | options | evidence | skeptic's objection + answer | revisit |
|---|---|---|---|---|---|
| MD-01a MWA library | **Java `mobile-wallet-adapter-clientlib` 2.1.1** (`Plugins/Android/FallRushMwa.java`: LocalAssociationScenario → authorize(auth_token) → op → close, on a worker thread), no Kotlin, Unity's default GameActivity | (a) clientlib-ktx 2.1.1 · (b) clientlib-ktx 2.2.1 + compileSdk 37 in custom unityLibrary *and* launcher templates · (c) Java clientlib 2.1.1 | First APK build: AGP 9.1.1 `processDebugMainManifest` fails: "Namespace 'com.solana.mobilewalletadapter.clientlib' is used in multiple modules": -ktx 2.1.1 and clientlib 2.1.1 share it. 2.2.1 moved -ktx to `…clientlib.ktx` but both 2.2.1 AARs say `minCompileSdk=37` (aar-metadata); Unity 6000.3 targets 36. clientlib 2.1.1: own namespace, `minCompileSdk=1`. API read with javap from the AAR (authorize 8-arg with auth_token, getCapabilities, signTransactions, signMessagesDetached, signAndSendTransactions) | "the low-level API is more code and ages worse than -ktx" → it is the layer -ktx itself wraps (same protocol, same wallets); 150 lines; moving to -ktx 2.2.x is a one-file change once Unity targets 37 | Unity target API 37, or a wallet behaving differently from the -ktx path |
| MD-10 build disk | Android dev builds: **IL2CPP C++ config Release** (code generation stays OptimizeSpeed); APK stays a Development build | (a) Unity defaults (Debug C++, speed codegen) · (b) Release + OptimizeSize · (c) Release + OptimizeSpeed | the default first build left 12 GB in `Library/Bee` (7.8 GB debug objects, 2.1 GB objcopy symbol copies) and took the Mac to 988 MB free (228 GB disk, other worktrees). (b) was tried: NDK r27c clang crashed (signal 11 in the "AArch64 Pointer Authentication" pass on `MapInfo.BuildHazards`, FallRush.Net__1.cpp, at -Os) → (c) | "Release C++ hides native crashes" → crashes in our code are C# (managed stack traces still in Development builds) or rush-core (its own Rust build, unaffected) | ~~free disk ≥ 30 GB~~ removed by Akash (27 Nov): builds print free space, no floor. 27 Nov: the same clang pass crashed again, in `Generics__57.cpp` at -Os, yet the identical command compiled fine alone (3 s, twice), so it is transient (likely memory pressure from parallel sessions); `m1-android-build.sh` retries once on a compiler crash |

### MD-11: the emulator runs GLES 3; phones keep Vulkan (27 Nov)
- **Seen:** on the fra34 AVD (Android 14 ARM64, `-gpu host`, Apple M2) the dev APK on Vulkan never loads its first
  scene: the `UnityGfxDeviceW` thread sits at 100 % sys inside the emulator's gfxstream path for minutes, no managed
  code runs. With `-force-gles` (Unity player arg, passed as the `unity` Intent extra) it boots in seconds:
  "OpenGL ES 3.0 (4.1 Metal)" and the M0 parity run passes 10/10.
- **Decision:** the device scripts add `-force-gles` only when the serial is `emulator-*`; the APK's graphics API
  list is unchanged (Vulkan first), so phones are measured on Vulkan. The emulator's fps numbers are not M1 evidence.
- **Skeptic:** "you are testing a renderer the phone will not use". True for rendering; the parity, the wallet, the
  relay and the match logic do not depend on it, and every fps / input claim in A11 comes from a phone.

### MD-12: the M0 local match runs the Arena program (7KUt…gwv4), not the live id (27 Nov)
- This worktree's `programs/` still declares the live id, and the app's guard refuses it. `tools/mobile-relay/local-arena.sh`
  exports `arena-w3` (program, rush-core, maps, shared TS, keeper) read-only into `.mobile-stage/`, builds with
  `--features "arena localnet"`, swaps the live id for the Arena id in the staged keeper copy only (W3's keeper program
  switch is not committed yet) and refuses any config naming the live id or fallrush.fun. No shared file is edited.

### MD-04: keys on the phone; the hosted relay holds none (27 Nov, PROVISIONAL until the skeptic review + a signed match)
- **Decision:** the phone builds and signs every transaction from its own config (`Mobile/Config/*.json`, staged into the
  APK only): `submit_input` and `join_lobby` with the session key (fee payer = session, as `rollup.ts buildErTx`),
  `create_session_v2` with the session key + the wallet (MWA `signTransactions`; a Keystore dev key on the local stack).
  `tools/mobile-relay/relay.mjs` orchestrates the join (`p2Join`'s steps), forwards signed bytes, polls confirmations
  and streams the World account through the browser bundle running as a key-less observer. The relay chooses only the
  slot (0..11) and the blockhash; validity, top-up and accounts come from the phone's config.
- **Proof so far:** C# bytes = `packages/chain` ix.ts / p2.ts / session.ts with web3.js 1.99.0 for submit_input (3 batch
  shapes), join_lobby (3 slots), create_session_v2 (3 arg sets), revoke (`Tests/PhoneTxTests.cs`,
  `tools/mobile-relay/fixtures/make-phone-fixtures.mjs`); relay guard tests (`tools/mobile-relay/relay.test.mjs`).
- **Alternatives rejected:** (a) wrap the bundle with a remote signer: `buildErTx` signs synchronously with local
  `Keypair`s, a network round trip per input cannot fit; (b) the phone talks to the ER RPC directly: needs the World
  intake (subscription, gap/stall handling) ported to C#; the relay keeps it and sees only public data.
- **Skeptic review (27 Nov) and what changed:**
  1. **Session rotation:** the phone made one session key forever, so the second create would hit "already in use".
     The relay now asks with `rotate` when the token PDA exists but can't be reused; the phone makes a fresh key and
     reports it. A token that landed while its confirmation timed out is adopted (as rollup.ts does).
  2. **Seated wallet:** keeps its token with a 0 margin (rollup.ts `keep`).
  3. **Blockhash and cluster:** a relay-supplied base blockhash could make the wallet's signature valid on another
     cluster. The phone now fetches the create_session blockhash from its own config's base RPC.
  4. **Rate limit:** the phone signs at most 1 create_session per 60 s and 5 per hour.
  5. **Stale traffic on reconnect:**
     - the send queue is cleared on reconnect;
     - relay ask ids are unique across connections;
     - inputs sent before the join get a 255 confirm.
  6. **Duplicate joins:** one join per connection at a time.
  7. **p2Join parity:**
     - match filter (`ours`);
     - slotTaken retried only for an auto slot;
     - "match not readable" times out;
     - cosmetic comes from the config.
     - Not ported: harden #9 `otherTab` (one phone = one player) and `useSession:false` (the phone always uses a session).
  8. **Pending sweep:** pending inputs time out even while the RPC is failing.
  9. **Input validation:** a 0x05 frame is forwarded only when its fee payer is that phone's session key and it calls
     the program.
  10. **Threading:**
      - the socket loops run on the thread pool;
      - the config is read by a boot coroutine, not a main-thread busy-wait;
      - a session key that the Keystore can't persist stops the connect (fail closed).
  11. **Open:** `hello` is unauthenticated, and plain ws:// on a hosted relay = a malicious relay. Both are bounded by the
      phone-side checks above. M1 hosting uses wss.

### MD-01 confirmed by the kill test (27 Nov)
The Java clientlib 2.1.1 bridge passed authorize, signMessage, reauthorize and signTransaction with fakewallet
(`docs/proof/a11/wallet-kill-test.txt`). MD-01 is no longer provisional for the bridge. A run against a production
wallet on the phone is still owed before M5.

### MD-11 update: the emulator boots with `-feature -Vulkan` (27 Nov)
The emulator died twice: the app, opened by hand from the home screen without `-force-gles`, started on Vulkan, and
gfxstream logged "bad color buffer handle" before the emulator exited. `scripts/m0-android-device.sh` now boots it with
`-feature -Vulkan`: the guest reports no Vulkan, so Unity picks GLES 3 for any launch. Normal launch: 60 fps in the
menu (frame p95 16.7 ms). The slow matches were the validator stack sharing the 8 GB Mac, not the emulator.

### MD-13: release signing (27 Nov, Akash approved creating the keystore)
- Keystore: RSA 4096, PKCS12, alias `fallrusharena`, cert SHA-256 `70:D5:67:E8:…:6E:76:F0:D2`, at
  `~/.config/fall-rush/android/release.keystore`. Passwords are in `release.env` next to it (mode 600). Both are
  outside the repo and must be backed up: losing them means no update can ever be signed.
- `scripts/m5-android-release.sh` sources the env file, and `MobileBuild.AndroidRelease` sets the keystore in memory
  only and clears it after the build. Checked: the password occurs 0 times in the build log, and ProjectSettings keeps
  no keystore path.
- First signed release APK: 52 MB, apksigner verifies, boots on the emulator at 60 fps.

### MD-14: local notifications instead of FCM (27 Nov, Akash)
- The app schedules its own reminders (`FallRushNotify.java`: AlarmManager inexact, POST_NOTIFICATIONS on Android
  13+). No Firebase account and no server push for now.
- Verified on the emulator: the notification is posted on the `fallrush` channel.

## Review fixes (27 Nov, after docs/arena/reviews/MOBILE-REVIEW.md)

### MD-15: where hostile input is cut off: in Java, before Unity (S1 / S2), plus a pinned relay
- **Finding:** shared game code reads `Application.absoluteURL` query params and launch args in 50+ places (`?onchainurl=`,
  `?server=`, `?dev=1`, `?autobet=`, `?chain=` …), and the launcher activity is exported + BROWSABLE.
- **Options:**
  - (a) patch every reader in shared code behind `#if UNITY_ANDROID`: dozens of shared edits, and the next new reader
    is open again;
  - (b) ignore args only in `ChainConfig`: covers the relay URL, but not the server target, `?dev=1` or `?autobet=`;
  - (c) **chosen:** our own activity (`FallRushActivity extends UnityPlayerGameActivity`) cleans every Intent before
    Unity reads it:
    - the data URI becomes exactly `fallrusharena://watch` or `…/duel/<id>`, or nothing;
    - all extras are dropped;
    - in a non-debuggable APK `updateUnityCommandLineArguments` returns null (Unity's own hook, `UnityPlayerGameActivity.java:34,75`).
- **Defence in depth:**
  - On Android players `ChainConfig.FromArgs` returns `MobileProfile.Build()`: the target and the relay come from the
    shipped phone config (`mobile.relay`), and `LiveGuard.CheckConnect` refuses any URL that isn't that pin. The guard
    runs at `OnChainSession` start and again before every socket.
  - S7: non-loopback endpoints need wss:// / https://; loopback only in development builds; the network security config
    has no cleartext except localhost.
  - Debug triggers read args only through `MobileDebug`, which compiles to "no args" without `DEVELOPMENT_BUILD`; their
    boot hooks sit inside `#if UNITY_ANDROID && DEVELOPMENT_BUILD`. Source-scan tests enforce both.
  - Release builds refuse to stage `devOnly` configs (the local stack).
- **Consequence:** no release APK can play on-chain until an Arena devnet config with a wss:// relay exists
  (`FRA_RELEASE_NO_CHAIN=1` builds a chain-less release for the S2 on-device check). That is a decision for Akash
  (hosting the relay).
- **Red team (agent review of the implementation, 27 Nov), best objection:** "the Java cleaning still trusts a
  *debuggable* APK's `unity` extra for any intent, so in a development build a web page (`intent://…;S.unity=…;end`)
  controls the launch arguments that shared code reads outside MobileDebug. With `-fallrushOnchainAuto … -fallrushOnchainShot
  session.v2.bin`, the autoplay screenshot overwrites the key file" (A7). → **Answer:** the `unity` extra is now kept
  only for an explicit, data-less, non-VIEW, non-BROWSABLE start (adb), and selectors are cleared, even in development.
  The release path (no extra, no args, links reduced to kind + id) and the relay pin held up under review (report §C).

### MD-16: the relay hello proves the session key (S5, wire v2)
- The relay sends a fresh 32-byte nonce per connection. The phone signs
  `0xFF ‖ "fallrush-arena/relay-hello/v2" ‖ 0x00 ‖ nonce ‖ wallet ‖ session` with the session key. The 0xFF first byte
  can't start a Solana message, so the signature can't be replayed as a transaction.
- The wallet binding is proven later: by the wallet's own signature on create_session_v2, or by an on-chain token whose
  authority is that wallet. The relay forwards 0x05 only after a valid token for (session, wallet), verifies every Ed25519
  signature, and checks the program and discriminator of every forwarded tx. Caps per IP and per connection; it binds to
  127.0.0.1 behind Caddy (TLS).
- Byte equality phone ↔ relay: `tools/mobile-relay/fixtures/hello_v2.json` (node:crypto) is checked by both test suites.
- **Rejected:** the wallet signs the hello (an MWA popup on every connect); TLS client certificates (no PKI for players).

### MD-17: key custody fixes (S3 / S4 / S10)
- **Missing ≠ failed.** `FallRushKeystore.load` throws on a present-but-undecryptable blob. The C# store moves it aside
  (`*.aside-<ms>`) and fails closed with a plain message; the next attempt first retries the moved-aside copies (a
  transient Keystore error heals with the same key), then makes a new key. No key file is ever overwritten
  (`Files.move` without REPLACE_EXISTING) or deleted.
- **AAD per role** (`fallrush-arena/session/v2`, `…/session-pending/v2`, `…/devwallet/v2`, `…/blob/<file>`). v1 blobs
  are migrated, then moved aside.
- **Rotation is the phone's decision.** It reads the token PDA on its own base RPC:
  - a valid token: refuse to create;
  - a token that exists but is expired: the new signer is a *pending* key, promoted only after the phone itself reads
    the new token (`valid_until` > now);
  - an RPC error: refuse.
  The old key is moved aside (lamports can still be swept). The 1/min and 5/h throttle now persists in a file.
- `allowBackup=false` with data-extraction / full-backup exclusions; generated seeds are zeroed; release logs show
  shortened addresses and no URLs.

### MD-18: red-team findings on the Step 1 fixes and what changed (27 Nov)
One red-team agent read the implementation (not the lead's summary). Its findings, each fixed:
| # | Finding | Fix |
|---|---|---|
| A1 | The relay's `bh.er` was signed into every input: a base blockhash passed off as the ER's makes each input a valid devnet tx that burns the session top-up (~27 s for 2M lamports) | ER blockhash only from the phone's own rollup RPC (1 s refresh); `bh` and `sign.er` ignored (test) |
| A2 | Relay DoS: spectate-then-play kept `joined`, forwarded any slot, one token on 64 connections filled the global pending cap; join permits held across phone asks; no backpressure | relay agent (reset on join, slot = joined slot, one live connection per session / wallet, permits off asks, backpressure, rate limits, IPv6 /64) |
| A3 | Watch signed whatever the relay asked and opened MWA; any web page could start Watch | Watch = throwaway in-memory keys, signs nothing, no wallet; a link shows a WATCH / NOT NOW prompt |
| A4 | S6 bypass: true frame then forged frame for one tick | two hashes for one tick, or a relay ahead of the chain by > 30 ticks = mismatch |
| A5 | A twice-failed key was replaced on the next tap; rotation not crash-safe; sign-out swept only the current key | no fresh key while an un-unlockable one exists unless the player taps START OVER; `cur.next` then rename; retired keys swept |
| A6 | Relay adopted a replayed old create tx's token for a new session | relay switches `k.session` only on its own confirmed send, plus `sessionSig` (new key signs the connection nonce) |
| A7 | Dev builds: web page sets launch args | see MD-15 answer |
| B | rich text from relay errors; RPC redirects; oversized frames re-parsed; fixed `.tmp` name | `richText=false`; `redirectLimit=0`; oversized frames dropped whole; unique temp names |
Deferred (noted): classic CREATE / JOIN on the phone still resolves a loopback game server (not on-chain; hide classic mode
on Android before M5); the gate check is time-of-check on the phone (the program's P8 fix is the real guard: Phase 2 lead).

## Step 2: input quality (27 Nov, MOBILE-REVIEW N1–N4)

### MD-19: the phone's input rules (window from the arena, capped resends, a clock that survives stalls)
All in `#if UNITY_ANDROID` blocks of the shared session / clock (the WebGL build is unchanged: B3 proof) and in
`Mobile/Net/PhoneInputPolicy.cs`. The web has the same N2 / N3 flaws; they are reported to the web owner, not fixed here.
- **N1, window.**
  - The phone plays at the program default (window 8, lead T+4, extra 0) until its own rollup RPC has read
    `World.input_lead` (@198: 0 → 8, else clamp 8..13, as `sim.rs`).
  - Then it uses the arena's window and restores the session's starting extra lead (+2).
  - The lead keeps the session's full 4-tick margin: lead = min(5, window − 4), so 13 → T+5 (as the web) and 8 → T+4.
  - In a development build, the launch arg `-fallrushOnchainWindow` still wins.
  - Before: every non-emu target assumed 13, so on an arena at 8 the extra lead climbed to +4 and batches started at
    T+7…T+9 against a T+8 limit.
- **N2, resends.**
  - A refused batch is resent at most once, then dropped.
  - The transport never sends a byte-identical transaction. Ed25519 is deterministic, so the same batch under the same
    blockhash has the same signature and the rollup drops it. Such a send waits ≤ 1 s for the next own ER blockhash.
    A re-wait keeps its first time, and the queue expires even while disconnected.
  - The relay forbids an extra ComputeBudget instruction, so a fresh blockhash is the only way to make a resend unique.
- **N3, clock.**
  - The snap threshold is 3 s of chain time at the current rate: 90 ticks at 30/s as before, 21 at 7/s instead of 13 s.
  - Off devnet, the measured rate comes only from the ticks since the last stall (first arrival per tick) and keeps the
    last good value. On devnet the clock keeps its fixed 30/s (`NominalRateOnly`, which the rollup really runs at), so
    there only the snap and the restart below apply.
  - **Restart on refusal, gated:** a batch refused as too far ahead counts toward a clock restart. The clock restarts
    only when all three hold:
    1. a second refusal comes within 1 s of the previous one;
    2. the last restart is ≥ 2 s ago;
    3. the phone's own chain read (CrossCheck, every 2 s) agrees the clock runs > 4 ticks ahead. That read's age counts
       from the request's send time, so tick + rate × age is an upper bound of the chain.
    With no own read, there is no restart.
- **N4, counters.** One `[onchain] phone input:` line every 10 s:
  - status counts (ok / late / window / slot / 4 / session / other);
  - refusals split into first send vs resend, and resend-cap drops;
  - clock refusals, restarts, and relay-only refusals ignored;
  - the transport's avoided / expired duplicates.
- **A/B (pending a device run):**
  - `ARM=asis|lead13|read|read8 tools/mobile-relay/local-arena.sh quickplay`; arms need the phone's own signing
    transport (SIGNED=1).
  - Each run records chain truth: `world2-recorder.mjs` reads the raw World account over the local rollup's websocket and
    writes one file per account and match serial, in the keeper daemon's world2.bin format.
  - Then it runs `tools/fullchain/input-health.py` on each file.

Simulation, not a device (`docs/proof/a11/clock-stall-sim.cs` = the EditMode test's scenario). Worlds arrive every
0.1 s; there is a 4 s chain stall; batches every 0.1 s are refused by the program's window rule; the phone's own read
comes every 2 s. Clock error 5 s after the stall, window 13 (window 8 gives the same):
| rate | web rule | phone rule |
|---|---|---|
| 7/s | 0.4 ticks | 0.6 (3 restarts) |
| 15/s | −4.6 | 0.9 (4) |
| 30/s | **39.5, every batch refused** | 1.4 (3), none refused |

Known limits:
- A delivery gap followed by a burst compresses first arrivals, so the measured rate reads high for a few seconds. The
  web's rule has the same bias.
- At 3 parts per tick and 20–30 ticks/s, the 64-entry ring spans < 1.5 s, so the rate stays nominal.

**Red team's best objection** (agent review of the code; an earlier draft of N3 restarted the clock on every relay-reported
refusal): *"On devnet the clock uses its fixed rate, so the only part of the fix that runs there is a hard clock reset
on every relay-reported status 2. There is no rate limit and no check against the phone's own chain reads. That puts the
least-trusted signal in charge of the clock, on top of a window-8 lead that already has less margin than the session
requires."* **Answer:** accepted, and fixed:
- a restart now needs two refusals within 1 s, ≥ 2 s since the last restart, and the phone's own chain read agreeing;
- a relay that fakes refusals cannot move the clock (EditMode `FakeRefusalsCannotMoveTheClock`);
- the window-8 lead is T+4 with the full margin;
- the devnet scope is stated above.
The red team's other findings are fixed as well:
- the identity dry run was blind to uncommitted edits and now diffs the working tree;
- the +2 extra lead is restored;
- the duplicate-queue expiry no longer resets;
- the counters are logged;
- the arms need SIGNED=1 and the quickplay arms pin `-fallrushOnchain local`;
- input-health output is written per file, and the recorder splits files by match serial;
- the test script runs on the Android target by default;
- `PhoneRate` is cached per instant;
- the dead `FirstHeldAt` is removed.

## Steps 4–7: Watch, Bet + Chaos, Ghost Duels, ship (28 Nov, no phone: emulator / Mac only)

### MD-20: M2 Watch on the phone: our own feed + a native 2D board now, W6's 3D scene when it merges
- **What:**
  - `Mobile/Watch/`: `ArenaFrameFeed` (ClientWebSocket) in W6's record format and contract (W6-02);
  - `ArenaWatchModel` (frames.md v1: dedupe after a resume, reload drops preview frames, 30 Hz playback);
  - `ArenaBoard2D`, the plan's 2D fallback, native and needing no rush-core (W6-03).
  - The gateway URL is pinned per target in the shipped config (`mobile.gateway`, the same rules as the relay).
- **Why not wait for W6:** its `Arena/**` C# is not merged (no files may be added there), and the 2D board is the
  plan's own fallback. The feed keeps W6's contract, so W6's `IArenaFrameSource` can wrap it with a thin adapter.
- **Test:** EditMode on W6's recorded Final (4172 frames, 71 verified beats) and the synthetic reload;
  `scripts/m2-android-watch.sh` replays the recording through W6's `serve.mjs` over adb reverse (emulator).
- **Red team's best objection:** *"M2 shows a gateway-chosen world whose identity the phone never ties to a chain
  account, and M3 bets with an uncapped session key on the config's fixed arena. They are joined only by slot number
  and gateway names, so the bet you sign is not provably on the match you watch."* **Answer:** accepted and fixed. The
  bet sheet:
  - labels from chain state only (Seat N, the arena number, the match key);
  - turns betting off on the board unless the gateway's `match` equals `Arena.match_account`;
  - counts a Market or DropQueue only while it points at that match.
  The board's "verified" count is labelled as the gateway's own report. Request to W6 / Track C: put the arena id and
  key in `snapshot`, so a League world can be tied to the chain.

### MD-21: M3 Bet + Chaos: one approval, then the session key; 30-minute crowd sessions; tap twice
- **One wallet approval:** `create_session_v2` + `INIT_CHIPS` + `delegate_sim(6,0,0)` in one Solana transaction.
  After that the session key alone signs faucet / place_bet / buy_drop on the phone's own rollup RPC, never through
  the relay.
- **The token has no spending cap** (markets.md §4.3): sessions the sheet creates last 30 minutes, the approval text
  says so, and every bet or drop needs a second tap to confirm. A send that timed out is "pending" for 60 s (it may
  still land).
- **Offered:**
  - Champion and Final winner;
  - Chaos Drops, only when the program's readable sale rule holds (the Final's RUSH, this match, < 3 bought, 150-tick
    cooldown).
- **Not offered:**
  - Qualify markets (they never open in final-only matches);
  - sealed bets (markets.md §11).
- **Proof:** every instruction from the production builders equals Anchor 0.32.1's encoding of the committed IDL
  (`econ_v1.json`). The local run is `CROWD=1 local-arena.sh match-signed` (the keeper's economy on).
- **Champion during RUSH:** the sheet pauses Champion bets while a rush runs (markets.md §5's client rule). Only the
  program fix (§10.1, the Phase 2 lead) stops a bot that signs directly.

### MD-22: M4 Ghost Duels at the stub stage
- The Duel program (`open_duel` / `submit_run` / settle) has no owner, and rush-core ghost bodies (R10) have not
  started, so no Duel can be played or settled. The M4 gate is blocked outside mobile.
- **Built now:**
  - GhostTrack v1: kinematic per-tick samples from any frames.md stream. It is byte-exact, cross-checked against an
    independent Python writer: the recorded Final's champion is 66,800 B, id `c58a9011…`.
  - SAVE & SHARE CHAMPION GHOST on the board, and replay of a saved ghost.
  - `fallrusharena://duel/<32 hex>` links: a ghost on this phone replays; any other id says plainly that sharing needs
    the Duel program.
  - The lid-haptic rule (tested).
  - Portrait for the Duel (B8) and the share sheet.
- **Copy:** a ghost is "a replay of a recorded run". "Replayable and physically valid" is reserved for when the program
  verifies runs.

### MD-23: M5 size cuts (B9): Medium stripping for release, with an Android-only preserve list
- Release builds strip managed code at Medium (dev stays Low). What must stay comes from an editor
  `IUnityLinkerProcessor` that acts only on Android builds. An `Assets/link.xml` would also reach the WebGL build
  (B3). Kept in full: the FallRush assemblies (reflection on the menu, Java → C# callbacks) and the Input System.
- Measured by `scripts/m5-android-size.sh`: Low and Medium release APKs built on one commit
  (`docs/proof/a11/apk-size.txt`).
- ASTC and symbols: no change. Symbols are not in the APK; texture formats are left as is.

### MD-24: device wallet by default; wallet apps optional; the relay's devnet gas tank pays the first session (A11 G4)
- **Why:** on Akash's phone the app said it had no wallet. The play path always opened Mobile Wallet Adapter, so a
  player without Phantom / Solflare could not play.
- **Decision:**
  - At first launch the phone makes an Ed25519 **device wallet**. It is stored like the session key (AES-GCM, wrapped by
    the Android Keystore, AAD `fallrush-arena/devicewallet/v1`, never logged, backups off) and never leaves the phone.
  - It is the authority and fee payer of the Quick Match session. MWA is used only after the player taps "use a wallet
    app instead", which links one. Unlinking or signing out goes back to the device wallet.
  - The pick lives in one place, `PhoneWallet.Pick` (tested); the transport, the bet sheet and sign out all call it.
  - Copy: "Device wallet (devnet test chips)". It is not a custody product and holds no real money.
- **SOL:** a new device wallet has 0 SOL, and create_session_v2 needs about 0.004 SOL (token rent + the 0.002 top-up).
  `relay.mjs --fund-from <payer.json>` (off by default) sends up to 0.006 SOL to a wallet below 0.0048 SOL before it
  asks for the session:
  - at most once per wallet;
  - at most 3 new wallets per IP per day;
  - at most 0.25 SOL per relay process (`--fund-budget-sol`).
  There are no airdrops on devnet.
- **Red team's best objection:** the relay now holds a key, and a script can make wallets to drain the payer.
  **Answer:**
  - It is the operator's devnet payer, not a player key. MD-04 still holds: the relay holds no player key and signs
    nothing a player would sign.
  - The drain is bounded by the caps above and the per-process budget. Devnet SOL has no value.
  - Without `--fund-from` the phone's session fails with "insufficient funds" (plain words), never silently.
- **Needs the lead / Akash:** run the VPS relay with `--fund-from` (a public deploy, and a devnet payer with budget).
  Until then a device wallet can't open a devnet session on app.fallrush.fun.

### MD-25: an installed wallet app is the default; the device wallet is the fallback (A11 G6, Akash: "on a Seeker, use the Seeker's own wallet")
- **Pick** (`PhoneWallet.Pick`, tested):
  1. The player chose the device wallet → device.
  2. A wallet app is linked or installed → the wallet app. This is MWA authorize, `solana:devnet`, identity "Fall Rush
     Arena" / https://app.fallrush.fun / favicon.png. On a Seeker it is the Seed Vault wallet.
  3. Otherwise → the device wallet.
- **"Installed":** an activity resolves `solana-wallet:` VIEW. The manifest's `<queries>` makes wallet apps visible on
  Android 11+.
- **Fallback:** a decline, a failure or no wallet → the device wallet, with one line: "No wallet app found — playing with
  the device wallet" or "Wallet app declined — …".
- **What is remembered:** a decline and the menu-line switch are saved as the player's choice, Keystore-wrapped and
  kept across restarts. "Not found" and time-outs are not saved.
- **Seeker wording:** "Seed Vault wallet" when Build.MODEL is "Seeker" and the manufacturer starts with "Solana Mobile"
  or the brand is "solanamobile" (docs.solanamobile.com, "Detecting Seeker users"). It is wording only, since these
  values can be spoofed. Everywhere else the text says "wallet app". **Not tested on a Seeker.**
- **SOL:** the relay gas tank funds any new wallet (`k.wallet`, whichever kind), so an MWA wallet on devnet gets its
  session SOL too.
- **Red team's best objection:** every PLAY now switches apps on phones that have Phantom installed only for other uses.
  **Answer:** a decline is remembered, and the menu line switches back in one tap. The authorize asks for devnet only.
