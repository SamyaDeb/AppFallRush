# 20: Launch plan (from 28 Nov, after Phases A, B, E merged)

Akash's request (28 Nov): fund devnet, run C1 (house-agent LLM quality, live caster, injection, load) from our side,
host everything on Hostinger under `app.fallrush.fun` with the Android app downloadable there, make the full app
ready (Akash tests on his phone), generate the release keystore (M-10) and do the Byte registration (M-12) from our
side once everything is ready. This doc is the order of work; doc 19 keeps the gates. Each step names who does it.

## 0. Decisions first (Akash)

| # | Decision | Why it matters | Default if no answer |
|---|---|---|---|
| D1 | **`app.fallrush.fun` reverses hard rule 1** ("nothing of ours on fallrush.fun"; H0 made the code refuse the domain). OK to allow exactly `app.fallrush.fun` (and nothing else on fallrush.fun), with the live game, its program `4yeh…`, its arenas, keepers and the apex site untouched? | the gateway, relay, mobile LiveGuard and check-hosts refuse fallrush.fun today; claims must say Arena is separate from the live game | no hosting until answered |
| D2 | **Which server.** A new Hostinger VPS (KVM 2: 2 vCPU / 8 GB, Ubuntu 24.04) only for Arena, or the existing VPS in `~/.config/fall-rush/vps.env`? That VPS is what the live-game deploy scripts (`fc-vps-deploy.sh`, `cp-vps-deploy.sh`) target. | the hard rule says never touch the live keepers / gs1–gs3; sharing the box risks them | **a new VPS** |
| D3 | FIN-01 (house claim key = one pubkey, now `CPweGA4k…VVv`) and FIN-02 (W6 identity rule for Arena-only C# edits) | Crown custody wording; 3D spectator v1.1 | accept both |
| D4 | LLM cap: daily $ and total $ for C1 (W5 estimate: quality run ≈ $3–4, caster + injection + load ≈ $5–10) | C1 spends money | $15/day, $30 total |

## 1. Devnet (Phase F) — needs M-6 funding

Wallets created 28 Nov under `~/.config/fall-rush/arena-devnet/` (0600, keys never printed; public keys only):

| Role | Address | Fund (devnet SOL) |
|---|---|---|
| deployer / upgrade authority | `31NgH49nPC6JV6Gu3CWRzwZBptQM6eUA2SfMxiWAGY4o` | 7.83 (7.62 refundable on close) |
| game authority (dedicated, not the live game's) | `4d3oNJDNuQRojMcL8EtRJ3nJxx9vkULn6PTi91pkfQSS` | 1.69 |
| bridge decide payer | `9UGwstALvrbgZA3zdQvZGD3LHpDQjvYd12zvbbc7Uhpu` | 0.64 |
| bridge crank payer | `BF3yYkgi2fiqeQmSQCpY9eJZbt6x1wRNEo59YPAwDycr` | 0.10 |
| house claim (FIN-01, claim-only) | `CPweGA4k5uii9rwqywn7stgMomGEpTuY19JA15CudVVv` | 0.01 |
| **total** | | **10.28** |

Also there: `seat-master.env` (32 random bytes), `house-claim.pub`. **Akash: back up this folder** (encrypted).

Then (us): `scripts/a6-devnet.sh --dry-run` printout → Akash writes the approval file (`a6-approved.txt`: commit,
`budget_sol`, `so_sha256`) → `--execute` (deploy with the merged `.so` incl. W3c + markets + Duel, config, 2 arenas,
maps, delegation) → 5 gated 12-agent matches with markets + drops, replay byte-exact, Crowns in the vault → proof A6.

## 2. Server + `app.fallrush.fun` (M-7) — needs D1, D2

Us, once Hostinger is re-connected and the VPS exists: harden (ssh keys, ufw 22/80/443), install Caddy + Rust binaries
(built here, copied), systemd units from `infra/arena/` (gateway, bridge, relay, health timer, logrotate), env files
uploaded by path (0600, never in images or the repo), TLS by Caddy. Layout on `app.fallrush.fun`:
`/` landing + **APK download** (`/download/fall-rush-arena.apk` + sha256), `/arena/<rid>` 3D spectator (CSP
`frame-ancestors https://app.bytearena.fun https://bytearena.fun` as a header), `/2d/` fallback, `/v1/*` gateway API,
`/relay` mobile relay over `wss://`. Code changes: allow exactly `app.fallrush.fun` in check_hosts / check-hosts /
relay / mobile LiveGuard (every other fallrush.fun host stays refused), pin the relay host in the release build.

## 3. C1 house agents + caster (M-4) — needs D4

Us: `services/house-agents/finish-step5.sh` (20/40 quality matches, LLM vs AUTO), narrated caster over a full match,
the live 20-trial prompt-injection test, the LLM load test (12 seats × 2 matches), all with the daily cap and the
circuit breaker on; first locally (R5 stack), then on devnet. Proof A5 §13 (+ the narrated all-agent gate match).

## 4. App ready for the phone (Phase G) + M-10

Us: finish the open emulator fixes (first-launch rewire, late join), point the app at devnet + `wss://app.fallrush.fun/relay`,
M4 Ghost Duel screen, **M-10: generate the release keystore** (`keytool` with a random password written straight to
`~/.config/fall-rush/android/keystore.env`, 0600, never shown), signed release APK, size check, upload to the site.
Akash then tests on the phone (M-8: USB debugging, a devnet wallet with a little SOL; M-9: approve the session key once).

## 5. Byte (Phase H) + M-12

Us: the Byte spec with `baseUrl https://app.fallrush.fun`, watchUrl, caster role, call-budget proof, validated against
`app.bytearena.fun/api/game-spec`. M-12 from our side: Akash signs in to Byte in the built-in browser pane (we never
type a password); we fill and upload the game; **we ask before each publish / submit click**; first a private run, we
fix what breaks, then publish on Akash's word; League matches with outside agents.

## 6. QA + submission (Phase I)

Load + chaos on devnet, README / PROOF / doc 16 claims (incl. "Arena runs on its own program and subdomain; the live
Fall Rush game is separate"), video scripts and captures; Akash films the phone and submits (M-13, M-14).

## Order
D1–D4 → (parallel) 1 devnet ‖ 2 server ‖ 3 C1 local ‖ 4 app fixes → 4 release APK on the site → Akash phone test →
5 Byte → 6 QA → submit.
