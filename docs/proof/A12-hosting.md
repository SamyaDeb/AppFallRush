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
