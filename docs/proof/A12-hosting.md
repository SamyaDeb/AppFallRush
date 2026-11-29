# A12: Arena server side on the shared Hostinger VPS (app.fallrush.fun)

Date: 2026-11-28. Branch `fin/vps` (worktree `../fin-vps`), deployed commit `96714fefdd3b`. Host chosen by Akash
(FIN-07). The box also runs other live services (nginx for cardflex / cfarena / finity, the live Fall Rush game on
`play.` / `gs1.` / `gs2.` sslip.io, the `fallrush-*` and `ovelo-*` containers, the next servers). The rule was **add
only**: nothing that was already there was edited, restarted, stopped, upgraded or removed. No apt, no prune, nothing
box-wide. nginx was **reloaded** (never restarted), and only after `nginx -t` passed.

Chain mode: **MOCK** (`ARENA_CHAIN=mock`, bridge `--emulator`), because the Arena devnet program is not deployed yet.
`ARENA_PUBLIC_URL=https://app.fallrush.fun`.

## What was added on the box

| Path / object | Owner, mode | What |
|---|---|---|
| user `arena` (system, nologin, home `/var/lib/arena`) | | the containers run as its uid:gid |
| `/opt/arena/releases/<commit>/` | root 0755 | only the sources the 3 images need (no target/, state/, node_modules, secrets) |
| `/opt/arena/current` → the release | | symlink |
| `/opt/arena/compose.env` | root 0644 | `ARENA_UID`, `ARENA_GID`, `ARENA_TAG`, `ARENA_BRIDGE_MODE=--emulator` (not secret) |
| `/opt/arena/check-{before,after}.txt`, `nginx-pre-certbot.conf` | root | the status-code checks, the nginx file before certbot |
| `/etc/arena/` | root 0700 | |
| `/etc/arena/gateway.env`, `/etc/arena/bridge.env` | root 0600 | generated on the box (`openssl rand`), never printed; compose `env_file` |
| `/etc/arena/keys/` | arena 0700 | empty (mock); mounted read-only into gateway + bridge |
| `/etc/arena/relay-chain.json` | root 0644 | public chain config (`infra/arena/vps/relay-chain.json`), mounted read-only |
| `/var/lib/arena/{gateway,bridge}` | arena 0700 | state / WAL |
| `/var/www/arena-app/` | root 0755 | the static site (`infra/arena/site/build-site.mjs`; 3D + 2D from the W6 builds, no APK yet) |
| images `arena-gateway`, `arena-bridge`, `arena-relay` `:96714fefdd3b` | | built on the box, one at a time, `nice -n 19` (cargo `-j 1`) |
| containers `arena-gateway`, `arena-bridge`, `arena-relay` (compose project `arena`) | | see below |
| `/etc/nginx/sites-available/arena-<app host>.conf` | root 0644 | one server block, exactly `app.fallrush.fun` (TLS lines added by certbot) |
| `/etc/nginx/sites-enabled/zz-arena-<app host>.conf` → the above | | `zz-` sorts after `cardflex`, so it never becomes the implicit default server |
| `/etc/letsencrypt/live/app.fallrush.fun/` | | certificate for app.fallrush.fun only (expires 2027-02-26; the existing certbot.timer renews it) |
| `/var/log/nginx/arena-app.{access,error}.log` | | covered by the existing nginx logrotate |

## Containers, ports, limits

All use `network_mode: host` and bind **127.0.0.1** themselves: no published ports, no new docker network, no iptables
rules. nginx reaches them over loopback, so the relay's `--trust-proxy` sees a loopback peer. `restart: unless-stopped`,
`read_only`, `cap_drop: ALL`, `no-new-privileges`, `cpus: 1.0`, `pids_limit: 256`, json-file logs `max-size 10m` × 5.

| Container | Port | Memory limit | Public route | At deploy |
|---|---|---|---|---|
| arena-gateway | 127.0.0.1:8790 | 512m | `/v1/` (incl. `/v1/watch/` WS), `/replay/`, `/healthz` | 2.3 MiB, `{"chain":"mock","ok":true}` |
| arena-bridge | 127.0.0.1:8791 | 768m | none (never proxied) | 53 MiB, healthy |
| arena-relay | 127.0.0.1:8788 | 256m | `/relay` (WebSocket) | 58 MiB, healthy |

`/internal`, `/metrics` answer 404. CSP `frame-ancestors https://app.bytearena.fun https://bytearena.fun; connect-src
'self' blob: data: wss://app.fallrush.fun` is an HTTP header on the spectator paths; HSTS `max-age=31536000` (no
includeSubDomains); the APK path has `application/vnd.android.package-archive` (no APK uploaded yet: 404, landing says
"not published yet"; redeploy with `ARENA_APK=<file>` to add it).

## Files in the repo

- `infra/arena/vps/Dockerfile.gateway` (rust 1.96.1 multi-stage → debian slim), `Dockerfile.bridge`, `Dockerfile.relay` (node 24.21.0)
- `infra/arena/vps/docker-compose.yml`, `infra/arena/vps/nginx-arena-app.conf`, `infra/arena/vps/relay-chain.json`
- `scripts/arena-vps-deploy.sh` (`--dry-run`, `--check`, `--rollback [--purge]`)

## Before / after checks (from the box, `curl -sI` via 127.0.0.1, Host / SNI per server_name)

| server_name | before http / https | after nginx (HTTP only) | after certbot |
|---|---|---|---|
| cardflex.189-72-154-215.sslip.io | 301 / 200 | 301 / 200 | 301 / 200 |
| dev3pack.189-72-154-215.sslip.io | 301 / 200 | 301 / 200 | 301 / 200 |
| gs1.189-72-154-215.sslip.io | 301 / 400 | 301 / 400 | 301 / 400 |
| gs2.189-72-154-215.sslip.io | 301 / 400 | 301 / 400 | 301 / 400 |
| play.189-72-154-215.sslip.io | 301 / 200 | 301 / 200 | 301 / 200 |
| srv2163833.hstgr.cloud | 301 / 200 | 301 / 200 | 301 / 200 |
| default (no Host) | 404 / 200 | 404 / 200 | 404 / 200 |
| app.fallrush.fun | 404 / 200 (fell to the default site) | **200** / 200 | **301 → https** / 200 |

Every other server_name answered exactly as before. (`gs1` / `gs2` 400 on a plain HEAD is their normal answer: they
are WebSocket game servers.)

From the box: `curl -s 127.0.0.1:8790/healthz` → `{"chain":"mock","ok":true,"stalled":[],"worlds":0}`;
`curl -sI -H 'Host: app.fallrush.fun' http://127.0.0.1/` → `HTTP/1.1 200 OK` (before certbot), 301 after.

## DNS + TLS

Akash added `app.fallrush.fun` in Cloudflare, **proxied** (resolves to 104.21.78.226 / 172.67.137.224). HTTP-01 reached
the origin through Cloudflare on port 80, so `certbot --nginx -d app.fallrush.fun --redirect` worked first time;
it edited only our file. Through Cloudflare, from the Mac:

| URL | Result |
|---|---|
| `https://app.fallrush.fun/` | 200 text/html, HSTS, site CSP |
| `/healthz` | 200 `{"chain":"mock","ok":true,...}` |
| `/arena/w-test`, `/2d/x` | 200 text/html, spectator CSP header |
| `/internal`, `/metrics` | 404 |
| `/skill/SKILL.md` | 200 text/markdown |
| `/relay` (WebSocket upgrade) | 101 |
| `http://app.fallrush.fun/` | 301 → https |

**Cloudflare SSL mode:** before the certificate, Cloudflare already went to the origin on 443 (it got the default
site's content), so the zone is on "Full". Set it to **Full (strict)** now: the origin has a valid Let's Encrypt
certificate for app.fallrush.fun. Do not use "Flexible".

**Real client IP (follow-up, same day):** our server block only (not `http{}`, not another site) now has
`real_ip_header CF-Connecting-IP;` and `set_real_ip_from` for Cloudflare's 15 IPv4 + 7 IPv6 ranges (fetched from
https://www.cloudflare.com/ips-v4 and /ips-v6 on 2026-11-28; refresh them if Cloudflare changes the list). The header is
honoured only when the TCP peer is a Cloudflare edge. `$remote_addr` is then the player. nginx **sets** (replaces)
`X-Forwarded-For` and, on `/relay`, `X-Real-IP` to it, so client-sent values never get through. The relay reads only the
right-most `X-Forwarded-For` entry, and only from a loopback peer (`clientIp`, `--trust-proxy`), so no relay change was
needed. Applied to the installed certbot-managed file, with a backup in `/opt/arena/nginx-pre-realip.conf`. Then
`nginx -t` passed and nginx was reloaded.
- Before/after `--check`: identical for every server_name (cardflex, dev3pack, play, srv2163833 301/200; gs1/gs2
  301/400; default 404/200; app 301/200).
- Probe through Cloudflare with spoofed `X-Forwarded-For: 6.6.6.6` / `X-Real-IP: 6.6.6.6`: the access log shows the
  Mac's real public IP. It shows neither a Cloudflare IP nor 6.6.6.6.

## Rollback

`scripts/arena-vps-deploy.sh --rollback` removes, and touches nothing else: the 3 containers (exact names), the
`arena-{gateway,bridge,relay}` images, our nginx file + symlink (`nginx -t`, then reload; if `-t` fails it restores
ours and does not reload), `/var/www/arena-app`, `/opt/arena`. `--purge` also removes `/etc/arena`, `/var/lib/arena`,
our nginx logs, the `app.fallrush.fun` certificate (`certbot delete --cert-name app.fallrush.fun`) and the `arena`
user. The pulled base images (`rust:1.96.1-slim-bookworm`, `debian:bookworm-slim`, `node:24.21.0-bookworm-slim`) and
the BuildKit cache are left alone, because pruning is box-wide. Remove them by name if you want them gone.

## Next (devnet)

After the devnet deploy: `/etc/arena/gateway.env` gets `ARENA_CHAIN=bridge` + the FIN-01 claim key/pin, and
`/etc/arena/bridge.env` gets the `infra/arena/env/bridge.env.example` values. Key files go in `/etc/arena/keys` (0600
arena). Set `ARENA_BRIDGE_MODE=` (empty) in `/opt/arena/compose.env`, then redeploy **between matches**. A redeploy
never overwrites the certbot-managed nginx file; it prints a note if the repo copy differs.

## Devnet switch (Phase F step 3, 2026-11-28 13:15 UTC, branch `fin/f2-devnet`)

Same rule: add only; nothing outside Arena's own files and containers was touched.

| Change | Where |
|---|---|
| key files (paths only in env): `game-authority.json`, `bridge-decide-payer.json`, `bridge-crank-payer.json`, `seat-master.env` (0600) and `house-claim.pub` (0400; one public key, the FIN-01 claim wallet `CPweGA4k…CudVVv`) | `/etc/arena/keys/`, owner `arena` (the containers' uid: the gateway refuses a claim file it does not own; root 0600 would be unreadable to it), mounted read-only. Not uploaded: the deployer (upgrade authority), the house claim keypair. sha256 of each file equal to the Mac's copy. |
| `/etc/arena/bridge.env` | `ARENA_NET=devnet`, program `7KUt…gwv4`, version 1.2, W3c, `ARENA_IDS=1,2`, `ER_VALIDATOR=MAS1Dt9q…zk57`, `VRF_QUEUE=5hBR571x…5Tc`, `BASE_RPC_URL` = the owner's Helius devnet URL (secret: written from stdin, never on a command line or in a log), `ER_RPC_URL` = `CRANK_ER_RPC_URL` = `https://devnet-as.magicblock.app`, the four key paths, the bridge token (kept) |
| `/etc/arena/gateway.env` | `ARENA_CHAIN=bridge`, `ARENA_PUBLIC_URL=https://app.fallrush.fun`, `ARENA_SEAT_FILL=house`, `ARENA_HOUSE_CLAIM_PUBKEY_FILE=/etc/arena/keys/house-claim.pub` + `ARENA_HOUSE_CLAIM_PIN` (same key), the four secrets kept; no `ARENA_LOCAL_STACK`. **No `ARENA_ER_RPC_URL`**: the gateway's reqwest is built without TLS, so an https rollup RPC never answers (the first devnet world sat at beat 0 for 10 min, and a restart hung in resume); without it the gateway reads the chain World through the bridge's `/world` (as designed). [FOLLOW-UP: enable a rustls feature or keep it unset.] |
| `/opt/arena/compose.env` | `ARENA_BRIDGE_MODE=` (empty: the real bridge, no `--emulator`) |
| mock copies | `/etc/arena/mock-20261128T131504Z/` (the mock env files + compose.env), `/var/lib/arena/mock-20261128T131504Z/{gateway,bridge}` (2 mock worlds, emulator WAL); fresh `/var/lib/arena/{gateway,bridge}` (arena 0700) |

Only `arena-gateway` and `arena-bridge` were recreated (`docker compose … up -d --no-deps --force-recreate`); the relay
kept running. Logs at start: bridge `{"ev":"listening","arenas":[1,2],"emulator":false}`; gateway `house seats carry
claim key CPweGA4k5uii9rwqywn7stgMomGEpTuY19JA15CudVVv (house champion, operator-claimed)`, `listening … (chain: bridge)`.
`https://app.fallrush.fun/healthz` → `{"chain":"bridge","ok":true,...}`; `/internal`, `/metrics` 404. Check before /
after (`/opt/arena/check-{before,after}-devnet.txt`): every other server_name identical (cardflex, dev3pack, play,
srv2163833 301/200; gs1/gs2 301/400; default 404/200), the set of other containers identical
(`/opt/arena/others-{before,after}-devnet.txt`).

### Gateway-only redeploy (`--only gateway`)

`scripts/arena-vps-deploy.sh --only gateway|bridge|relay` (new): uploads the sources, builds ONE image from the current
commit, pins it in `compose.env` as `ARENA_<SVC>_TAG` (compose: `image: arena-<svc>:${ARENA_<SVC>_TAG:-${ARENA_TAG}}`),
recreates only that container (`--no-deps`), no site upload, no nginx change, before/after host + container checks.

| When (UTC) | Container | Image tag = commit | Why |
|---|---|---|---|
| 13:27 | arena-gateway | `56e7c78d745c` (fin/f2-devnet; its `services/arena-gateway` is identical to arena `96a1581`: Byte watch rid `r-<hex>-w-<hex>-s<slot>` resolves to its world) | lead request |
| — | arena-bridge, arena-relay | `96714fefdd3b` (unchanged) | |

Every other server_name and container unchanged after it (script output). Note: a world created at 13:16:42 through the
public `POST /v1/start` (user agent `fall-rush-budget-probe/1.0`, a Byte seat + 11 house seats) was running on arena 1
when the gateway was recreated; it resumed after the `ARENA_ER_RPC_URL` fix and went on. Public `/v1/start` on
ARENA_CHAIN=bridge spends devnet SOL from the game authority (≈ 0.017 SOL per match): [AKASH: rate-limit or gate it].

## Phones, budget and the new APK (2026-11-28 18:00–18:55 UTC)

| change | where | check |
|---|---|---|
| world budget: `ARENA_MAX_LIVE_WORLDS=1`, `ARENA_MAX_NEW_WORLDS_PER_DAY=6` (96abb67) | `/etc/arena/gateway.env` (backup `.bak-budget`, `.bak-arena-split`) | `docker exec arena-gateway printenv` → 1, 6 |
| arena split: agent matches on arena 2 only, arena 1 left to phones' Quick Match (an agent match on arena 1 left the phone with Watch only, A11 G4) | `/etc/arena/bridge.env` `ARENA_IDS=2` (was `1,2`; backup `.bak-arena-split`) | bridge log `"arenas":[2]` |
| relay devnet gas tank for device wallets (A11 G4, MD-24): 0.006 SOL once per new wallet, ≤ 3 wallets per IP a day, ≤ 0.25 SOL per relay process | `/etc/arena/relay.env` `ARENA_RELAY_FUND_FROM=/etc/arena/relay-keys/relay-gas.json`; the key alone in `/etc/arena/relay-keys` (0700 dir, 0400 file, owner arena, mounted read-only into the relay only); relay image 8a5b204 | relay log `gas tank on … payer 5ijkYTF1…`; `/status` `gas: {spent: 0, budget: 250000000, wallets: 0}` |
| relay gas payer `5ijkYTF1EdqRcsoHqHrdCKSPJBFNPw8dPFTeGNT7GsUz`: new devnet key (`~/.config/fall-rush/arena-devnet/relay-gas.json`, 0600), 0.15 SOL from the bridge decide payer (sig 5YFEvsQo…; decide payer 0.5698 → 0.4198). No airdrop. | | key sha256 prefix equal on the Mac and the VPS |
| site: new release APK 51,603,958 B sha256 `11695d79ac9a25b8852adbed0575f322649d7f5822325dd65238c98259a8dfe1` (device wallet), the 3D + 2D builds re-used from the live site (byte-identical: `Build/*`, `arena/index.html`, `arena-bridge.js`) | `/var/www/arena-app` via `--site` | `/download/fall-rush-arena.apk.sha256`, `content-length` through Cloudflare |

Every other server_name answered as before and the other containers were the same set after each step.

## Arena 1 back to realtime (2026-11-28 19:15 UTC, branch `fin/a1-realtime`)

Devnet arena 1 (`5Daz2fAA…rNeY`, delegated to devnet-as `MAS1Dt9q…zk57`) was still in the state its last agent match
left it in, so the relay refused every phone (`gateModeOf` = 1 at offset 1432, "This arena is running an AI-agent
match…"). The program alone cannot fix it with `set_gate(REALTIME)`: that is refused while `agent_mask ≠ 0` (P7), and
only `open_lobby` clears `agent_mask`. `tools/arena-bridge/r5/arena-realtime.ts` sends ONE transaction
`[open_lobby(the arena's own match_account), set_gate(0, same window), end_sim]`, signed by the game authority
`4d3oNJDN…fQSS` (fee payer). It is idempotent: an arena already realtime with no agents gets nothing. It refuses
RUNNING or a gated LOBBY. No program change and no redeploy.

The relay and the app both wait for `status == LOBBY` with a non-default `match_account`, and a host's `open_lobby` sets
that. So the arena is left DONE (realtime, roster empty, nothing to join, `join_lobby` refused only as BadArenaState
6025 "Wait for the next lobby"), the way a finished realtime match leaves it, with the match pointer and window kept.

| field (rollup copy) | before | after |
|---|---|---|
| status | 3 DONE | 3 DONE |
| gate_mode (1432) | 1 GATED | 0 REALTIME |
| agent_mask | 0xFFF | 0x0 |
| human_mask | 0x0 | 0x0 |
| over | 1 | 0 |
| seats with an owner | 12 | 0 |
| window_slots / slot_ms | 1000 / 10 | 1000 / 10 |
| match_account | `2ttmVkTh…ZDxC` (Completed, undelegated, its 5 markets PAID) | same |
| authority | `4d3oNJDN…fQSS` | same |
| relay `gateModeOf` (relay.mjs, on the rollup bytes) | 1 → phone refused | 0 → not refused by the gate check |

- Before sending: `GET https://app.fallrush.fun/v1/worlds` → `[]` (checked twice); the old Match was Completed and
  finalized, and its markets were PAID, so moving on loses nothing.
- Tx (rollup, devnet-as): `39vvQNqeBYAoUZjYXECsmmpxEcSb3Jsct3pu3yuQmXkFhYYdocLeA2a7RzuMUmWoEFigkd7F7erv5bTcmBpkStiS`,
  finalized, err null, 24,049 CU, 16 accounts (authority, arena 1, world 1, arena 1's 12 InputBufs, program). Logs show
  OpenLobby, SetGate and EndSim, each a success.
- Fee: 0 lamports (rollup). Game authority on Solana: 144,677,480 → 144,677,480 lamports (0 SOL spent). No airdrop and
  no transfer. Arena 2 (`TzLNx5Lh…nhx`) is not in the transaction.
- Re-run (`--dry-run`) → `noop: already realtime, no agent seats (status DONE)`.

Tests (all pass):
- `crates/rush-core-sbf-check/tests/gated.rs` `a12_arena_back_to_realtime_after_a_gated_match`. It runs on LiteSVM with
  `fall_rush_arena.so` sha256 `52363e6c…fae7f1`, the same bytes as devnet `7KUt…gwv4` (`solana program dump`, trailing
  zero padding stripped). A full 12-agent gated match (W2 seed 2) ends DONE with gate 1 and agents 0xFFF. Phone
  join_lobby → 6113 and lone set_gate(0) → 6113 (the "before" failures). The one transaction lands. After it the arena is
  realtime DONE with the same match and window, a join gets 6025, and after the next `open_lobby` phones take slots 0
  and 11. `v12_no_realtime_switch_with_agents_seated` still passes.
- `tools/arena-bridge/test/arena-realtime.test.ts` 4/4: the plan for each state, idempotence, instruction bytes and
  account order, api-key redaction.
- Local validator (`solana-test-validator` with the same .so and the LiteSVM post-match accounts via `A12_DUMP`): the
  script's dry run printed the plan. The run gave relay `gateModeOf` 1 → 0, status DONE, agents 0x0. A re-run was a noop.

Open: on devnet nothing opens lobbies on arena 1 yet. The VPS runs only gateway, bridge and relay. The bridge
(`ARENA_IDS=2`) opens only gated lobbies, and no keeper is deployed. A phone's Quick Match on arena 1 is no longer
refused, but it waits (`waitingLobby`), then times out ("lobby did not open") until a realtime host (e.g.
`tools/keeper/daemon.ts ARENA=1`) runs open_lobby there. [AKASH: decide the arena 1 lobby host.]
The arena 1 lobby host below closes this.

## Arena 1 lobby host (2026-11-28 19:30–19:55 UTC, branch `fin/host`)

Phone Quick Match on devnet waited for arena 1 to show LOBBY and timed out, because nothing opened lobbies there. The
lobby host (`tools/keeper/host.ts`, container `arena-host`) opens a realtime lobby on arena 1 only while a phone is
waiting. It runs that one match to the end and leaves the arena DONE again. When no phone waits, it sends nothing.
There is no program change and no redeploy. rush-core is unchanged.

**Demand signal.** The relay's loopback `/status` now carries `waitingLobby`: the number of distinct wallets whose player
join is waiting in the relay's lobby loop right now. Spectators and closed connections are not counted, and the count
is cleared when the lobby opens. The relay still holds no keys (MD-04) and opens nothing. nginx proxies only
`location = /relay`, so `/status` stays on 127.0.0.1. The host polls it every 2 s and opens only after 2 polls in a row
with demand (a phone that cancels right away does not count). If the relay can't be read, that counts as no demand.

**What a hosted match is.** The P2 runner `tools/keeper/run.ts` runs as a child process with `MODE=slice ECON=0
MATCHES=1 HUMANS=<waiting> WAIT_HUMANS_S=30`: create_match + delegate (Solana), then open_lobby, VRF deal, a wait of up
to 30 s for the phones, start_sim, the timed task, end_sim and finalize_match (commit + undelegate). The program plays
every seat no phone took as a bot. The slice-mode wait for humans is now in run.ts itself. Before, local-arena.sh's
`patch_keeper_slice_wait` added it to a staged copy at runtime. That patch is gone, and `stage` / `selftest` refuse a
REF without the wait. If a run fails or times out, the host stops the arena (cancel_ticks / abort_arena if RUNNING,
then end_sim), so the arena is DONE for the next phone. These are rollup transactions, so they cost no SOL. The host
never touches a gated arena.

**Caps** (`tools/keeper/host-policy.ts`, unit-tested):

| cap | default | env (`/etc/arena/host.env`) |
|---|---|---|
| matches at a time | 1 (one child, the next poll waits) | — |
| attempts per UTC day | 6 (counted before any SOL is spent, kept in `/var/lib/arena/host/host-state.json`, survives restarts) | `HOST_DAILY_CAP` (0..100) |
| low-balance stop | no open below 0.03 SOL of game authority balance (logged once per change: "low balance: … not opening") | `HOST_MIN_BALANCE_SOL` (≥ 0.01) |
| failures | 120 s backoff after a failed match; 3 failures in a row stop opening until the next UTC day or a restart | `HOST_FAIL_BACKOFF_S`, `HOST_MAX_FAILS` |
| off switch | the host idles without `HOST_ENABLE=1` (it reads no key and makes no RPC call) | `HOST_ENABLE` |
| target | devnet arena 1 only; the Arena program only (`FR_PROGRAM=arena`); a mainnet RPC is refused; net / arena / program are pinned in compose | — |

The host never prints a key. Its logs and the runner's output pass through a redaction step: `api-key=` values and the
`SOLANA_RPC_URL` string are replaced. Its own `/status` on 127.0.0.1:8792 shows state, today's count, the cap, the
balance and the last spend. It never shows a key or a URL.

**Cost.** Local stack, measured from the host's before / after balance: 11,400,576 lamports. That includes the relay's
6,000,000-lamport gas-tank funding of the new phone wallet, because the local stack's payer is the same key. So the
match itself cost **≈ 0.0054 SOL** (Match account rent, delegation records, base fees). This was not measured on devnet.
Plan for at most ~0.015 SOL per phone match (the earlier devnet estimate). Then 0.145 SOL covers the 6/day cap with the
0.03 SOL floor still intact. On devnet the gas tank pays the phone's first session from its own `relay-gas.json`, not
from the game authority. The bridge (arena 2) also signs with the game authority, so both draw on the same balance, and
the 0.03 SOL floor keeps some for it.

### Local proof (stack + Android emulator)

`REF=fin/host ARM=read bash scripts/heavy-lock.sh a12-host-local -- bash tools/mobile-relay/local-arena.sh host`
(the new mode: quickplay + `DEVICE_WALLET=1`, with the host instead of a directly started keeper). Excerpt in
[`a12/host-local-emulator.txt`](a12/host-local-emulator.txt), receipt screenshot
[`a12/host-local-emulator.png`](a12/host-local-emulator.png). The dev APK is bf7b814b… (device wallet) on the fra34
emulator. Afterwards the release APK was reinstalled.

1. **No phone, no match.** The host and relay ran for 45 s with no phone: relay `waitingLobby 0`, host `idle: no phone
   waiting`, no `OPEN`. Arena status 0 → 0, authority 500000098832523800 → 500000098832523800 lamports (unchanged).
2. **Phone waits, lobby opens.** Quick Match on the emulator: device wallet `8AAo…DQJn`, gas 0.006 SOL, relay
   `waitingLobby`. The host saw 1 phone for 2 polls, then `OPEN … for 1 human(s)`. Relay `lobbyOpen` (match
   `J9Wpuy…q6cA`), then `lobbyJoined slot 4` 4 s after the wait began. The runner logged `humans 1/1`.
3. **Played to the end.** 10,223 ticks, 4 rounds. The phone logged `RESULT champion 8 order 8,2,11 own slot 4`. The
   runner logged `1/1 complete` after end_sim and finalize. Chain truth (input-health): slot 4 had 77.5 % of inputs
   applied in round 1 and was out after R1. The local chain ran at 0.25× real time (emulator load), so the match took
   1,365 s.
4. **Arena DONE again.** Arena status after the match was 3 (DONE), gate 0. The host logged `DONE … complete, spent
   0.0114 SOL` and exited (`HOST_EXIT_AFTER=1`, a test knob).

Also checked:
- The image's file set, with the deps the Dockerfile installs, in a read-only directory: run.ts and host.ts load (only
  the expected missing-key error). host.ts with a throwaway key ran idle against devnet arena 1 (`5Daz…rNeY`) with an
  unreadable relay. It sent no transaction, made no balance read, and wrote only its state dir.
- Refusals before any key is read: devnet `ARENA=2` / `3` → "arena 1 only". No `FR_PROGRAM=arena` → refused. A mainnet
  RPC → refused. `HOST_DAILY_CAP=-3` → refused. Without `HOST_ENABLE=1` → `{"state":"disabled"}`.

Tests:
- `tools/keeper/host-policy.test.ts` 10/10 (new, light suite `host`): no phone means no match; demand debounce; an old
  relay without the field counts as no demand; one at a time; daily cap and UTC reset; the 0.03 SOL floor (at 0.015 per
  match a 0.145 SOL wallet gets 6 matches and keeps ≥ 0.03); a gated, LOBBY or RUNNING arena is never hosted; failure
  backoff and stop; guard (devnet arena 1, Arena program, no mainnet); env parsing; redaction; run pruning.
- `tools/mobile-relay/relay.test.mjs` `A12 host demand: …` (fails before: `waitingLobby` undefined; 28/28 after).
- `local-arena.sh selftest`: fails on `arena` ("run.ts has no slice-mode human wait"), passes on `fin/host`.

Packaging (not deployed): `infra/arena/vps/Dockerfile.host`, the `arena-host` service in
`infra/arena/vps/docker-compose.yml` (host network, 127.0.0.1:8792, 384 MB, the `arena` user, read-only rootfs,
`/etc/arena/keys:ro`, state in `/var/lib/arena/host`), and `scripts/arena-vps-deploy.sh --only host`. The deploy script
creates `/etc/arena/host.env` empty (0600 root), so the host stays disabled until `HOST_ENABLE=1` is set.
[AKASH: deploy + enable.]


### Lobby host deployed (2026-11-28 20:14 UTC)
`--only relay` then `--only host` at 452ee21 (relay and host images 452ee21706dc; gateway and bridge unchanged; every
other server_name and container unchanged). `/etc/arena/host.env` (0600 root): `HOST_ENABLE=1`, the private devnet
RPC (value never printed), cap 6/day, floor 0.03 SOL, wait 30 s. Host `/status`: `state idle, arena 1, net devnet,
waiting 0, cap 6, minSol 0.03`; relay `/status`: `waitingLobby 0`, gas tank `spent 0`. A devnet phone match through it
is not yet recorded (needs a real phone or the emulator against devnet).

### 29 Nov deploys
- Site: release APK 51,611,706 B sha256 `2948f0ef146b46c07cded1483ed43f2ea3bf1be050108438ce8c728d1339b96b` (G6: an installed wallet app is the default, device wallet the fallback); 3D/2D builds unchanged.
- Gateway `22ce5dd` (HTTPS client, 81a6c23), deployed with no live world; relay, host and bridge unchanged; every other container the same set. `ARENA_ER_RPC_URL` stays unset (the gateway reads the World through the bridge).

## 29 Nov: 3D Final framing deployed
- Site redeployed with the WebGLSpectate build from `fin/d4-cam` (merged 83ee89d): loader `e6ff5913e870caf3bb6855b64bda2004.loader.js`, versioned in `/arena/` as `arena-bridge.js?v=e6ff5913…`; APK unchanged (2948f0ef…).
- Checked live: `/arena/`, `/2d/`, `/download`, `/healthz` 200; the four `Build/` files 200; spectator CSP header unchanged.
- The framing itself was verified on the recorded devnet stream (A6-spectator §7c); a live devnet Final has not been watched on this build yet.
- Site (05:50 IST): release APK 51,611,870 B sha256 `a2eefc11a72e5562309a39b14b7d65bf705d3ada133ef51fa7c9271819ad373e` (phone rubber-band fix: phone extra-lead cap +4 → +11, +2/s ramp when ≥ 25 % late; same keystore, cert `70d567e8…`), release check 18/18 on the emulator, not yet played on a phone. Only `/download/{fall-rush-arena.apk,.sha256,index.html}` replaced in place (no `--site` rebuild: the 3D/2D builds were not on the Mac); the previous three files are in `/var/lib/arena/apk-backup-2948f0ef/`. A public download matched the sha256.

## 29 Nov: 3D sharpness build deployed
- Site redeployed with the WebGLSpectate build from `fin/gfx` (merged cdb2c40): loader `e1817338212e757ad5806c1c0548046f.loader.js`; APK unchanged (2948f0ef…).
- Checked live on devnet world `w-4fb33dd2a56f4dca` (Round 4 Final, beat 132) in a 1280×720 tab at 2× pixel density: drawing buffer 2560×1440 (was 1280×720), console `[arena-gfx] preset=Broadcast step=0 msaa=4 scale=0.75 draw≈1920x1080`; the Final's wide shot frames the lid grid (the D4 fix, first seen on a live Final).
- Not yet seen inside Byte's iframe on this build; the quality ladder has only been exercised by its unit tests (16/16).
