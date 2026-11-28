# Checklist: Solana Mobile track

Source: `docs/arena/16-SUBMISSION.md` §9 and §2, `docs/proof/A11-demo-shotlist.md`, `docs/proof/A11-mobile.md`.
Status as of 2026-11-28. Live URL: https://app.fallrush.fun.

| Done | Requirement | Evidence | Status / waits on |
|---|---|---|---|
| [x] | Signed release APK | `docs/proof/A11-mobile.md`; commit 80c64f1 (signed APK 2cbaeebf..., release check 18/18 on the emulator, EditMode 230/230) | done; APK download link on https://app.fallrush.fun/download |
| [ ] | Test on a real phone (M-8 gate: fps, touch, thermal) | `scripts/m1-android-check.sh`; `docs/proof/A11-mobile.md` | pending: phone test (Akash). Emulator only until then |
| [ ] | Video filmed on a real phone | `VIDEO-SCRIPTS.md` (Solana Mobile script) | pending: Akash films |
| [ ] | Repo | repo `README.md` | pending push (Akash) |
| [ ] | Deck | doc 16 §10 (8 slides) | pending: build after devnet numbers |
| [ ] | MWA / Seed Vault connect shown; session key, no popups | `A11-demo-shotlist.md` (one approval, then the session key signs; MD-04, MD-21) | pending: real-phone wallet run (Akash); emulator uses Solana Mobile's fakewallet |
| [ ] | Real users (installs, duels / bets) listed | none | pending: distribution (Akash); no count until real |
| [ ] | dApp Store submission if required | `docs/arena/MANUAL-TASKS.md` line 37 | pending: Akash decides (account creation) |
| [ ] | Wallet identity domain set (S8) so the MWA sheet shows the app's domain | `A11-demo-shotlist.md` checklist | pending: Akash |
| [ ] | Relay over wss and devnet Arena deployment, so a release build plays on chain | `docs/proof/A12-hosting.md` (relay 101 on app.fallrush.fun); A6 proof | pending: 5 devnet gate matches (A6, running) |
| [ ] | Watch tab shows the 3D or 2D match | commit 41fa6b1 (2D verified), 3D fix running | partial: 2D done; 3D fix running |
| [x] | Ghost Duel described honestly (practice replay, no settlement in the app today) | `A11-demo-shotlist.md` (do NOT say "settled"); `A10-duels.md` | done in the script wording |
| [ ] | Push and submit | none | pending: Akash |

Pre-kickoff code provenance and Solana Mobile rules: [ASK DEV3PACK], `docs/arena/MANUAL-TASKS.md` line 37, pending Akash.
