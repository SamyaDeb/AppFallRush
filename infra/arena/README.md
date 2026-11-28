# infra/arena: server files for the Arena on devnet (doc 19 Phase F step 3) — DRAFT, NOTHING DEPLOYED

Gateway + chain bridge + mobile relay + the static spectator site on one small Linux host (systemd), behind Caddy for
TLS. Host (FIN-07, Akash): exactly `app.fallrush.fun` on its own VPS; no other fallrush.fun host is ours. Installing
needs the server, DNS, approval to open 80/443 (M-7) and the devnet deploy (M-6, `docs/proof/A6-devnet-plan.md`).

| File | What |
|---|---|
| `systemd/arena-gateway.service` | `services/arena-gateway` release binary, `127.0.0.1:8790`, state `/var/lib/arena/gateway`, `ARENA_CHAIN=bridge` |
| `systemd/arena-bridge.service` | `tools/arena-bridge` (`node src/main.ts`), `127.0.0.1:8791`, WAL `/var/lib/arena/bridge` |
| `systemd/arena-relay.service` | `tools/mobile-relay/relay.mjs`, `127.0.0.1:8788`, `--trust-proxy` (Phase G3) |
| `systemd/arena-health.{service,timer}` + `arena-health.sh` | every minute: `/healthz` (gateway, bridge), `/status` (relay); exit 1 = down |
| `Caddyfile` | the only public listener, one origin `app.fallrush.fun`: the static site (`/` landing + APK, `/arena/<rid>` 3D, `/2d/`; CSP `frame-ancestors https://app.bytearena.fun https://bytearena.fun` as an HTTP header on the spectator paths), `/v1/*` `/replay/*` `/healthz` → gateway (`/internal`, `/metrics` answered 404), `/relay` → relay `wss://`, gzip, HSTS; the bridge is never proxied |
| `site/build-site.mjs` | builds the static site (landing, APK + sha256, 3D, 2D, skill docs); `site/build-site.test.mjs` checks it and the Caddyfile |
| `logrotate/arena` | `/var/log/arena/*.log` daily, 14 kept, `copytruncate` (no restart needed) |
| `env/*.env.example` | variable NAMES (and public constants) only |

## Layout on the host
```
/opt/arena/releases/<commit>/     git checkout of the approved commit (no secrets), /opt/arena/current -> it
/etc/arena/gateway.env            0600 arena   (from env/gateway.env.example)
/etc/arena/bridge.env             0600 arena   (from env/bridge.env.example)
/etc/arena/keys/*.json            0600 arena   game authority, 2 bridge payers (copied by the owner, never via the repo)
/etc/arena/keys/seat-master.env   0600 arena   ARENA_SEAT_MASTER=<64 hex>
/etc/arena/house-claim.pub        0400 arena   ONE public key (FIN-01); the claim wallet's secret never comes here
/etc/arena/relay-chain.json       0644         public chain config for the relay (Arena program id, devnet-as URLs)
/srv/arena-app/                   the static site from site/build-site.mjs (no secrets), served by Caddy
/var/lib/arena/{gateway,bridge}   state (StateDirectory=), on persistent disk
/var/log/arena/*.log              service logs (logrotate)
```
Nothing secret is in an image, a unit or the repo: units reference env files by path; the env files reference key files
by path. The house claim wallet's secret stays with the owner; the deployer / upgrade authority never goes on the server.

## The site on app.fallrush.fun
`infra/arena/site/build-site.mjs` builds one static directory: at `/` the main game's landing (web/site, the page
fallrush.fun shows; Play / Live stay on https://fallrush.fun) built with `VITE_APP_DOWNLOAD_URL`, which adds a
"Download the app" navbar button (unset, as in every live-game build, the web/site dist is byte-for-byte unchanged);
`/download/` (size, sha256, install steps, a small link to `/arena/`), the Android app at `/download/fall-rush-arena.apk`
with its sha256 and size computed from the file at build time (also in `fall-rush-arena.apk.sha256`; without the APK the
button opens `/download/`, which says it is coming shortly), the agent skill at `/skill/`, the **3D Unity WebGL spectator at `/arena/<rid>`** (the page at
`/arena/index.html`, its absolute-path assets `/Build/*`, `/arena-bridge.js`, `/arena-config.js` at the root) and the
**2D spectator at `/2d/`** (the in-page fallback; the 3D page switches to `/2d/?…&why=<reason>`). Byte's watchUrl is
`https://app.fallrush.fun/arena/{{rid}}` (the gateway's default). Build on a build machine, then copy the directory:
```bash
# 2D with ARENA_BASE=/2d/, the 3D WebGL via ArenaBuild.WebGLSpectate -fallrushRelease (docs/proof/A6-spectator.md §7),
# the APK via MobileBuild (Builds/Android/FallRushArena-release.apk)
node infra/arena/site/build-site.mjs --out <dir> --build <commit> [--apk <file>]   # gateway wss://app.fallrush.fun, chain devnet
# on the VPS: ARENA_APK=<file> ARENA_UNITY_DIR=… ARENA_TWOD_DIR=… scripts/arena-vps-deploy.sh --site   (static only, no containers)
rsync -a --delete <dir>/ <host>:/srv/arena-app/
```
The spectator `Content-Security-Policy` (`frame-ancestors https://app.bytearena.fun https://bytearena.fun; connect-src
'self' blob: data: wss://app.fallrush.fun`) is an HTTP header from Caddy, never a `<meta>` tag (Byte ignores meta CSPs).
Check: `curl -sS -D- -o /dev/null https://app.fallrush.fun/arena/w-test` → 200, `text/html`, the CSP header; `/2d/x` →
the 2D page; `/download/fall-rush-arena.apk` → `application/vnd.android.package-archive`.
`tools/arena-frames/deploy/assemble-site.mjs` (3D at `/`, Cloudflare Pages `_headers`) stays for a separate spectator host.

## Install (owner-approved, after M-6 / M-7)
```bash
sudo useradd --system --home /var/lib/arena --shell /usr/sbin/nologin arena
sudo install -d -o arena -g arena -m 0700 /etc/arena /etc/arena/keys
sudo git clone <repo> /opt/arena/releases/<commit> && sudo ln -sfn /opt/arena/releases/<commit> /opt/arena/current
cd /opt/arena/current/services/arena-gateway && cargo build --release          # rush-core as a path dependency
cd /opt/arena/current/tools/arena-bridge && pnpm install --frozen-lockfile --prod
# env + key files: written by the owner, chmod 600 / 400 as above
sudo cp /opt/arena/current/infra/arena/systemd/arena-*.{service,timer} /etc/systemd/system/
sudo cp /opt/arena/current/infra/arena/logrotate/arena /etc/logrotate.d/arena
sudo systemctl daemon-reload
sudo systemctl enable --now arena-bridge arena-gateway arena-health.timer     # arena-relay: Phase G3
# Caddy (distribution package): this Caddyfile as /etc/caddy/Caddyfile (DNS for app.fallrush.fun → this VPS first);
# the site copied to /srv/arena-app (above)
```
Checks after start: `infra/arena/arena-health.sh` prints `ok` for each; `curl -s https://app.fallrush.fun/healthz`;
`ss -ltnp` shows 8790 / 8791 / 8788 on 127.0.0.1 only and Caddy on 80 / 443.

## Rules
- Never redeploy or restart the gateway mid-match (it closes spectator sockets; worlds resume from the state dir); the
  bridge resumes from its WAL + the chain after a restart, but restart it between matches when possible.
- Update = a new release dir + symlink switch + restart between matches; roll back by pointing `current` at the
  previous release.
- The bridge needs its devnet switch first (app.ts `startFromEnv` refuses `ARENA_NET` ≠ `local`; Phase F step 3).
- `relay-chain.json`: start from `packages/chain/config/devnet.json`'s shape with the Arena program id `7KUt…gwv4`, the
  arena-1 PDA and devnet-as URLs [CHECK the field set with the relay's config loader]; the relay refuses the live
  program id and every fallrush.fun host but `app.fallrush.fun` (FIN-07).
- Monitoring to wire on top: the unit failure of `arena-health.service`, the gateway's P0 / `beat_stuck` alerts, the
  bridge's `treasury_low` / `ALERT_dropq_runway` lines, payer balances (A6 plan §6).
- `tools/mobile-relay/compose.yaml` remains the container alternative for the relay alone.
