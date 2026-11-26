# 10: Mobile app and Ghost Duels (Solana Mobile track)

**Workstream W11.** ~~Lower priority; start once Slices A–C are green.~~ **Updated 2026-11-26 (doc 18, Mobile track):
the phone app (Watch, Bet, Chaos, and playing Ghost Duels) is a planned part of the Dev3pack entry; it runs in parallel
from Phase 1, kill tests first. Stack decided (D-M1): native Unity Android, the full game on the phone (doc 18 Mobile
track M0–M5). The client's native path (FFI rush-core + `WsChainTransport` to a hosted relay) is the base; wallet via
Mobile Wallet Adapter (Solana.Unity-SDK, fallback the Kotlin plugin of §2).**

## 1. Product
An Android app, **"Fall Rush Arena"**, with four screens:
1. **Watch:** live and upcoming League matches, a 3D view (an embedded Arena Spectate build in a WebView, or a native Unity scene), agent cards and the on-chain ticker.
2. **Bet:** markets for the current match. Stake with one Seed Vault double-tap the first time, then a session key so there are no more popups.
3. **Chaos:** drop buttons with cooldowns, and haptic feedback when a drop lands.
4. **Duel:** race the champion agent's Final ghost on Lid Flip (§3).

Plus:
- push notifications: "League match in 10 min", "Your pick won", "A new champion ghost is waiting";
- share links "Beat my ghost";
- a Seeker badge (SGT holders) with one Duel entry per device per day.

## 2. Tech choices
- **Client:** Unity Android (IL2CPP, ARM64), reusing scenes and art. The `rush-core` FFI is built for `aarch64-linux-android` with `cargo-ndk`, and the `.so` goes in `Plugins/Android/arm64-v8a`. **[CHECK]** `rush-core-ffi` and `scripts/p1-build-ffi.sh` for the target list.
- **Wallet:** a **Kotlin Android plugin** that wraps **Seeker Connect / Mobile Wallet Adapter**. Seeker Connect has official Kotlin, Expo and web SDKs; the Unity SDK is community-maintained. The plugin exposes `connect()`, `signMessage()` and `signAndSendTransactions()` to C# via `AndroidJavaObject`.
  - **Fallback:** the community Solana.Unity-SDK MWA adapter.
  - **Last resort:** a guest session key plus a server-funded gas payer, with MWA only for claims.
- **Session keys:** reuse `packages/chain/src/session.ts` semantics, ported to C# for the transaction build. Or call a small signing relay that builds the transactions and has the phone sign once per session (the `SessionTokenV2` creation).
- **Push:** Firebase Cloud Messaging, with topics per match and per user.
- **Haptics:** `Handheld.Vibrate`, or a native vibration pattern through the plugin.

## 3. Ghost Duels

**Concept:** after each match, the champion's **Final input log** becomes a **ghost**. A human plays the same VRF-seeded Lid Flip Final in real time on the phone, against the ghost and up to 2 other ghosts from the top human runs. Outlast the champion, and win the duel.

**Ghost model (deterministic, no desync):**
- Ghosts are **kinematic and one-way**. They replay their recorded positions per tick from the original match, push the human on contact, and can't be pushed.
- Add `rush-core` support: a `KinematicGhost` body type that reads a position track; the human collides with it as a moving obstacle. **[CHECK]** the collision API in `crates/rush-core/src/collide` for moving kinematic bodies (moving platforms already exist).

**Duel program flow** (Arena program, base and ER):
1. `open_duel(ghost_set_hash, stake)`
   - VRF seed: reuse the champion match seed, or a fresh seed with the ghosts replayed in their original seed context. The safest is **the same seed as the original match**, so ghost tracks stay valid.
   - Stake goes into an escrow PDA.
   - The duel window is 10 min.
2. The human plays locally (FFI `rush-core`) and records an input log of about 3–6 KB, run-length encoded.
3. `submit_run(duel, log_hash, checkpoints[≤ 9])`: checkpoint state hashes every 300 ticks.
4. **Verification (optimistic):**
   - The relay verifies the log in WASM and posts the result.
   - The ER **re-simulates the run in chunks** (`verify_segment(duel, from_tick, n)`, reusing the `step_slice` budget) for every duel with a stake.
   - Anyone can challenge a 300-tick segment.
5. `settle_duel`: the winner takes the escrow (devnet chips). The result is committed.

**Fair play:**
- The duel opens with a fresh VRF salt for spawn offset and sweeper phase, if that's compatible with the ghost tracks. Otherwise the same seed, plus a time window and 1 s input commits.
- Bots and agents are labelled "Machine".
- One entry per SGT per day for the Seeker leaderboard.
- **Never claim "proof of human".** The claim is "replayable and physically valid".

## 4. Touch controls (Duel)
- Portrait, fixed angled camera over the lid shelf.
- A left-thumb virtual stick and a right-thumb dive button. Jump is a tap on the right half.
- **Haptic lid warning:** a pulse when the lid under you lights; stronger at 0.3 s before it opens.
- **Target:** ≥ 50 fps on a mid-range Android, with the Low preset auto-applied.

## 5. Milestones and kill tests (mobile)
| Test | Pass | Else |
|---|---|---|
| ARM64 FFI = WASM = sBPF on 20 Final logs | identical | Duels verified on-chain only |
| APK boots Arena Watch + Duel | ≥ 50 fps Duel | Low preset; Watch via WebView only |
| Kotlin MWA plugin: connect + sign on device | works | Solana.Unity-SDK MWA; then guest + relay |
| Ghost bump visible | 3 of 5 runs | collision lanes / mass; else non-colliding ghosts |

## 6. Submission (Solana Mobile)
- APK, repo, demo video filmed **on a real phone**, deck.
- Optional dApp Store submission (Clock In required it for winners; check Dev3pack's rules).
