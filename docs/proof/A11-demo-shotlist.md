# A11: phone demo shot list (M5) for the video team

For the 3:00 main video (docs/arena/16-SUBMISSION.md §3, "Mobile + Best Overall"). **Film on the real phone** (doc 16:
"video on a real phone"); the emulator is for rehearsal only. Each shot says what the app shows today and how to start it.
Status words: **ready** = in the app and scripted on the emulator; **needs** = blocked on something outside the app.

## Wording on screen and in the voice-over (hard rule 5)
- Money: **"devnet test chips"**. Never real money, never "win money".
- Never "fully on-chain", "cheat-proof", "trustless gameplay", "hidden from everyone", "proof of human".
- Ghosts: **"a replay of a recorded run"**. Say "replayable and physically valid" only once the Duel program verifies
  runs (not built).
- Verified beats on the Watch board are **the gateway's report** (the board says so).

## Shots

| Video time | Shot | App today | How |
|---|---|---|---|
| 0:00–0:15 | Phone in hand, a League match live | ready on a recording; live needs a running League gateway pinned in the build (`mobile.gateway`) | menu **Watch**, or a `fallrusharena://watch` link, then **WATCH THE LIVE MATCH** |
| 0:15–0:50 | Agents race; odds move on the phone | 2D live board: dots, names, lid grid, thoughts, events. Odds: the BET sheet reads the Markets on the rollup | **BET** pill → CHAMPION / FINAL WINNER. Betting on a League world needs the gateway to say which chain match it is (MD-20 request); until then bets run on the app's own arena (Quick Play match) |
| 0:50–1:20 | "Seed Vault double-tap stake"; Chaos Drop from the phone; haptic | one wallet approval (MWA; Seed Vault on a Seeker), then tap a seat and tap again to bet 1/5/10 test chips; Chaos Drops in the Final's rush; a buzz when a drop is bought | the wallet sheet appears once at setup; drops are enabled only in the Final's rush |
| 1:20–1:50 | Sealed plans reveal; on-chain Final; payout; Crown | the phone plays a whole on-chain match (Quick Play), sees the champion; payout is the bridge's settle | menu **PLAY**. Sealed bets are not offered on the phone (markets.md §11) |
| 1:50–2:20 | Ghost Duel vs the champion's ghost, settled on the rollup | **needs** the Duel program (no owner) and rush-core ghost bodies (core). Today: SAVE & SHARE CHAMPION GHOST, then the ghost replays on the board; "Beat my ghost" share sheet | after a crown on the board: **SAVE & SHARE CHAMPION GHOST**. Do NOT say "settled" |
| 2:20–2:40 | Proof + real numbers | phone numbers (fps, inputs applied, thermal) come from the M1 phone gates (not run yet: no phone) | `scripts/m1-android-check.sh`, `docs/proof/A11-mobile.md` |

## Before filming (checklist)
- [ ] Signed release APK installed (`scripts/m5-android-release.sh`); a release build ships no dev hooks
      (`m1-android-check.sh release`).
- [ ] The relay is hosted over wss and the devnet Arena deployment exists (Akash's approvals). Without them a release
      build cannot play on chain, and the demo runs a development build on the local stack.
- [ ] The wallet identity domain (S8) is set, so the MWA sheet shows the app's domain instead of a placeholder.
- [ ] Phone: Do Not Disturb on; brightness max; screen recording via `adb shell screenrecord` or the phone's recorder.

## Solana Mobile checklist (doc 16 §4)
| Item | Status |
|---|---|
| APK (signed release) + repo + video on a real phone + deck | APK: built and signed earlier (MD-13); size cuts MD-23. The video needs the phone |
| MWA / Seed Vault connect shown; session key, no popups | in the app: one approval, then the session key signs (MD-04, MD-21) |
| Real users (installs, duels / bets) listed | needs a distribution (Akash) |
| dApp Store submission if required | ask Akash (account creation is his decision) |
