# Mobile review (2026-11-27): verified findings register

**Scope:** `arena-mobile` (19+ commits on `arena` `78ac7a5`, through `52fadb2` / `d876a62`). Three independent
read-only reviews (security / custody, the input-apply diagnosis, build health and M2–M5 readiness), then spot checks
by the core session. **Verified** = re-checked by the core session in the code or files; **reported** = a reviewer's
code reading, to confirm with a test while fixing.

**Core checks:**
- the ARM64 digests in `docs/proof/a11/arm64-parity.txt` equal the vector headers, 10/10;
- `node --test tools/mobile-relay/relay.test.mjs` 4/4 (run it from the repo root: the fixture path is relative);
- the relay holds no keypair and no signing code;
- no keystore, APK or secret is committed;
- the "keystore" / "keypair" files are code: the Keystore wrapper and the Ed25519 library.

**Where M0–M5 stand:**
- M0 done on the emulator; the real phone is not connected yet.
- M1 ~60 %: a 4-round on-chain Quick Play works, but only 4 % of inputs were applied.
- M2 ~20 %, M3 0 %, M4 ~5 %, M5 ~40 % (done early: signed APK, deep links, notifications).

## Security / custody (S)
| ID | Sev | Finding | Status |
|---|---|---|---|
| S1 | **High** | **A deep link sets the relay URL.** `ChainConfig.cs:72,109` reads `onchain=` / `onchainurl=` from `Application.absoluteURL` (the last deep link). `LiveGuard.CheckConnect` (`:54-61`) checks only the target name and the live hostname. So `fallrusharena://watch?onchain=local&onchainurl=ws://evil/` points the app at an attacker's relay for spectate and the next PLAY. | **verified** |
| S2 | **High** | **Debug triggers ship in release.** `-m0wallet` (sign prompts), `-m0parity` and `-fallrushRelayKeys` (switches to the M0 protocol, where the **relay holds keys**) don't check `Debug.isDebugBuild` / `DEVELOPMENT_BUILD`, and the launcher activity is exported and BROWSABLE: any app (plausibly a web page via `intent://`) can start them. | **verified** |
| S3 | Medium | The relay's `rotate` flag makes the phone delete its session seed before the wallet signs a new one (`SignedRelayTransport.cs:369-378`). The rotation throttle lives in memory per transport. | reported |
| S4 | Medium | A transient Keystore error returns null (`FallRushKeystore.java:71-73`), which `SessionKeyStore.cs:21-29` treats as "no key" and overwrites the file. A funded key is lost silently. | reported |
| S5 | Med–High | The hosted relay is an open forwarder and a DoS target:<br>• `hello` is unauthenticated;<br>• spectators get `joined = true`;<br>• 0x05 frames aren't signature-checked, and `pending` is unbounded;<br>• `signed` replies are forwarded without checks;<br>• no connection or rate caps (MD-03 promised them);<br>• the Dockerfile binds `0.0.0.0`. | reported |
| S6 | Medium | The phone verifies nothing the relay sends (World frames, `joined`, confirms). A relay can fake state, results and success. It can't forge inputs or move funds. | reported |
| S7 | Medium | No TLS enforcement: `ws://` to any host is accepted, and `ClientWebSocket` ignores Android's cleartext policy. | reported |
| S8 | Low | MWA identity `https://github.com/fall-rush-arena` is a domain the project doesn't control, with a relative icon. No deauthorize path. | reported |
| S9 | Low | `RevokeSessionV2` is built but never called: no revoke or rent reclaim in the app. | reported |
| S10 | Low | Keystore details: no AAD per blob; `allowBackup` not set; seeds stay in managed memory; release logs show addresses, the deep-link URL and the relay URL (no secrets). | reported |
| S11 | Low | Vendored Chaos.NaCl (2014): `Verify` lacks canonical-S / small-order checks (used only in tests); needs an RFC 8032 vector test; a stray `replace regex.txt` is vendored. | reported |

## Input quality (N): why only 4 % of inputs were applied
| ID | Sev | Finding | Status |
|---|---|---|---|
| N1 | **High** | **Window mismatch.** `tools/mobile-relay/local-arena.sh` starts the keeper without `LEAD`, so `set_input_lead` is never called and the arena keeps `INPUT_WINDOW = 8` (`sim.rs:49`). The client assumes window 13 / T+5 for any non-emu target (`ChainConfig.ApplyRollupDefaults`, `:48-56`) and lets the lead climb to +4, so batches start at T+7…T+9 against a T+8 limit. `AdaptLead` then raises the lead further. The "falls back to 8" comments are stale: the fallback was removed upstream (`c7f4fe0`). | **verified** (no `LEAD` in the keeper line) |
| N2 | High | Resends are byte-identical (same blockhash; Ed25519 is deterministic), so they never land. `OnBatchConfirm` re-holds them and resets `HeldAt`, so the loop runs until the chain passes. That inflates `BatchesRejected` (25,434 for ~3,900 batches). The web has the same flaw, masked by window 13. | reported (verify) |
| N3 | Medium | 7 ticks/s is the setup: slice mode, 50 ms interval, ≈ 3 slices per tick. `OnChainClock.Rate` uses the measured rate only when 5 ≤ r ≤ 25.5, else a nominal 30, and recovers slowly (SlewDown 1 %, SnapTicks 90 ≈ 13 s at 7 ticks/s). | reported |
| N4 | Low | Counters mix kinds: `BatchesRejected` includes status 1 / 2 / 3 / 5 and every resend repeat. | reported |

## Build health / readiness (B)
| ID | Sev | Finding | Status |
|---|---|---|---|
| B1 | **High** | **Phone players can walk into a gated Arena lobby.** The relay treats `SlotTaken` 6023 as "try the next slot" (`relay.mjs:202`), so it walks into the free human slots of a gated lobby and breaks the beat hashes (Phase 1 review P8). The phone and relay must read `gate_mode` (Arena offset 1432) and refuse gated arenas (Watch only); program P8 adds the chain-side refusal. Map 6100–6113 to plain-language errors. | **verified** (relay line) |
| B2 | Medium | `MobileBoot.Install` (`MobileBoot.cs:15-20`) runs in every desktop-editor Play (the Mobile asmdef includes Editor). Wrap it in `#if UNITY_ANDROID`. | reported |
| B3 | Medium | The WebGL identity script diffs against the base **tip**, not the merge-base. It checks only `Scripts/**/*.cs` and 3 ProjectSettings keys. The proof is stamped `fe7633f +dirty`. Re-run at a clean HEAD with the merge-base and the full ProjectSettings / Packages / StreamingAssets diff. | reported |
| B4 | Medium | `StreamingAssets/mobile-chain/` isn't gitignored. A killed build leaves it behind and it would ship in the next WebGL build. Gitignore it and pre-clean. | reported |
| B5 | Medium | No test checks that the config's instruction discriminators and account lists match the committed IDL (`docs/arena/interfaces/fall_rush_arena.json`); today they are hand-copied hex. The current layout is compatible. | reported |
| B6 | Low | `librush_core.so` is gitignored, so a fresh clone builds an APK without the FFI. Add a build precheck. | reported |
| B7 | Low | "61/61 EditMode" is real but pure logic: 29 methods plus parameter rows, on desktop Mono. No device or PlayMode suite; no thermal, battery or input-health counters on the phone. | reported |
| B8 | Low | M4 wants a portrait Duel, but orientation is locked to landscape (`MobileBuild.cs:114`). Switch per scene. | reported |
| B9 | Low | APK size: dev 109 MB, release 52 MB. Levers: managed stripping Low → Medium / High with `link.xml`, ASTC, trimming scenes, splitting symbols. | reported |
| B10 | Info | The rebase onto `arena` is clean (no `client-unity` file changed on `arena`). `submit_input` / `join_lobby` discriminators match the IDL. | verified (merge-tree by the reviewer) |

## Plan gaps (owners needed; Akash)
- **Duel program instructions** (`open_duel` / `submit_run` / settle with optimistic verification, doc 10 §3): no owner.
  Proposed: the Phase 2 lead (program owner), with `program-duel.md` frozen first.
- **Markets / Chaos interface for the phone** (`place_bet`, `buy_drop`, odds source, session-key scope): unwritten.
  Proposed: the Phase 2 lead (W4 / W9), as `markets.md`.
- **W6 (Arena Spectate) has not started.** M2 path chosen by the review: native, with no WebView:
  - a C# `ArenaFrameFeed` reading the gateway frames;
  - `snapshot.world_bytes` through the parity-proven FFI;
  - the 3D client as the view;
  - the 2D fallback a port of `board.ts`, with `rc_hazards` added to `rush-core-ffi` (core).
- **Core:** ghost bodies (R10), and `rc_hazards` in the FFI with a vector test.
