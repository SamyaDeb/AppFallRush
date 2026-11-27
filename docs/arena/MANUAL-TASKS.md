# Manual tasks (yours, not the session's)

The autonomous session (`docs/arena/prompts/FINAL-AUTONOMOUS-PROMPT.md`) stops at each of these, marks the work
`[MANUAL M-n]` and carries on with everything else. When you finish one, tell it in chat: **"M-n done"** plus anything it
asks for (a file *path*, never a key or password in chat).

Secrets always go in files under `~/.config/fall-rush/` with `chmod 600`. Never paste a key, seed phrase or password into
the chat.

## Before you start the session

| # | Task | How | Time |
|---|---|---|---|
| **M-0** | Stop the other Arena sessions | In the app, stop (or archive) the critical-path, W5, W6 and mobile sessions. Check nothing of theirs is still running: `ps aux \| grep -E "heavy-lock\|mb-stack\|Unity\|bridge-shim"` (let a running job finish, don't kill it). | 5 min |
| **M-1** | Free disk space | ≥ 20 GB free, ideally 30 GB (`df -h ~`). Today: ~22 GB. Empty the Trash, delete old Unity `Library/` caches or `target/` dirs in worktrees you no longer use. | 10 min |
| **M-2** | Commit or drop the stray bridge work | `~/Downloads/cp-d2-bridge` has uncommitted edits (`app.ts`, `bridge.ts`, `emulator/chain.ts`, `test/r5-findings.test.ts`). Either commit them there (`git -C ~/Downloads/cp-d2-bridge add -A && git -C ~/Downloads/cp-d2-bridge commit -m "wip: R5 findings"`) or leave them; the session will look either way. | 2 min |
| **M-3** | Answer the open decisions | Read and answer in chat at the start (or let the session use its recommended defaults, which are reversible): **CP-02** claim-key model (recommended: A now, disclosed; D later); **CP-03** custodial-seat disclosure wording; **CP-07** refunds for late Chaos Drops that never land (recommended: none, disclosed); **W5-07** quality bar; Claude-only or a second LLM provider. | 15 min |

## During the session (it will ask when it needs each one)

| # | Task | When | How |
|---|---|---|---|
| **M-4** | LLM budget | Phase C1 | Raise the usage limit in the Anthropic Console (it stopped at 12 of 20 quality matches). Put the API key in `~/.config/fall-rush/arena-w5/` env file (already used by W5) and write the daily cap you allow (e.g. `$15/day`, total ≈ $20–40). |
| **M-5** | Devnet wallets | before Phase F | Create (with `solana-keygen new -o <path>`, in your own terminal) and keep under `~/.config/fall-rush/arena-devnet/`: deployer / upgrade authority, game authority (`devnet-game-authority.json` exists already — confirm), 2 bridge fee payers, a 32-byte seat master secret (`head -c 32 /dev/urandom > seat-master.bin; chmod 600`). Tell the session the **paths**. |
| **M-6** | Devnet OK + SOL | Phase F step 1 | Read `docs/proof/A6-devnet-plan.md` and `scripts/a6-devnet.sh --dry-run` output. Fund the deployer with ≈ 20 devnet SOL (faucet / airdrop / transfer: you do it), the others ≈ 2 / 0.5 / 0.5 SOL. Then say "M-6 done, deploy OK, budget N SOL". |
| **M-7** | Server + domain | Phase D4 / F3 / G3 | Rent or reuse a server (`~/.config/fall-rush/vps.env` exists — confirm it is OK to use). Choose a subdomain that is **not** fallrush.fun (e.g. `arena.<yourdomain>`), point DNS at the server, issue TLS (Caddy / certbot). Give the session SSH access the way you prefer (a host alias in `~/.ssh/config`), and say which host names serve: gateway API, spectator site, mobile relay (`wss://`). Approve opening those ports publicly. |
| **M-8** | The phone | Phase G2 | An Android 12+ phone (a Seeker if you have one). Enable Developer options → USB debugging, connect by USB, accept the "Allow USB debugging" prompt, check `adb devices` shows it. Install a wallet app (Phantom or Solflare), switch it to **devnet**, fund it with a little devnet SOL. |
| **M-9** | Wallet approvals on the phone | Phase G2 / G4 | When the session installs the APK and asks, tap **Approve** in the wallet for the session key (once) and for any devnet bet / Duel it asks you to sign. The session never signs for your wallet. |
| **M-10** | Android release keystore | Phase G6 | In your own terminal: `keytool -genkeypair -v -keystore ~/.config/fall-rush/android/release.keystore -alias fallrush -keyalg RSA -keysize 2048 -validity 10000`; put the passwords in `~/.config/fall-rush/android/keystore.env` (`chmod 600`). Back the keystore up somewhere safe. Give the session the paths only. |
| **M-11** | Push notifications (optional) | Phase G6 | Only if you want push: create a Firebase project, add the Android app, download `google-services.json` to `~/.config/fall-rush/android/`. Otherwise tell the session "skip push". |
| **M-12** | Byte Arena | Phase H | Create / log in to your Byte account, upload the spec the session prepared (`docs/arena/byte/…`), set the watchUrl, ask Byte to raise the call limit if needed, run the first **private** run, then publish when the session says the private run passed. Ask Byte the open questions (WebGL in capture, caster role, call limit, publication time). |
| **M-13** | Videos | Phase I3 | Film the phone demo on the real phone with the shot list (`docs/proof/A11-demo-shotlist.md` + the session's scripts); record voice-over if wanted; final edit. The session gives you screen captures, scripts and captions. |
| **M-14** | Push + submit | Phase I4 | Review the final diff, push to GitHub (`git push`), make the repo public if the hackathon requires it, tag `hackathon-start` if not yet done, submit to Dev3pack (Byte, Solana Mobile, Best Overall) with the links the session lists. dApp Store / Play submission only if Dev3pack requires it. |

## Questions only you can ask (send early)

- **Dev3pack:** is Arena code written before the 27 Nov 19:30 kickoff allowed (W1, W2-0, W3-0)? Solana Mobile track:
  APK only, or a dApp Store submission too? Must it run on a Seeker?
- **Byte:** WebGL in capture, the caster role, the 400-call limit, publication time.

## What the session does without you

Everything else: code, tests, reviews, decisions it is allowed to take (logged in `docs/arena/decisions/FIN-DECISIONS.md`),
local chain runs, Unity builds, emulator runs, devnet transactions with the wallets and budget you gave it (after M-6),
server setup over SSH (after M-7), docs, proofs, README, video scripts and screen captures.
