#!/usr/bin/env bash
# scripts/arena-vps-deploy.sh: Fall Rush Arena's server side on Akash's SHARED Hostinger VPS (A12, FIN-07).
# The box also runs other live services (nginx sites, the live game's containers, next servers). This script only ADDS:
#   user `arena` · /opt/arena (sources + compose.env) · /etc/arena (0700 root: env files, keys/, relay-chain.json)
#   /var/lib/arena/{gateway,bridge,host} · /var/www/arena-app (the static site) · images + containers arena-{gateway,bridge,relay,host}
#   /etc/nginx/sites-available/arena-<APP_HOST>.conf + sites-enabled/zz-arena-<APP_HOST>.conf (APP_HOST below)
# It never edits, restarts, stops, upgrades or removes anything else (no apt, no prune, nginx reload only after nginx -t).
#
#   scripts/arena-vps-deploy.sh [--dry-run]              deploy the current commit (MOCK chain until the devnet deploy)
#   scripts/arena-vps-deploy.sh --site [--dry-run]       the static site only (landing, /download/, spectators, skill docs) +
#                                                        the nginx "arena landing" block; never touches containers/images
#   scripts/arena-vps-deploy.sh --check                  status codes of every other server_name (+ ours), no changes
#   scripts/arena-vps-deploy.sh --rollback [--purge]     remove only Arena's containers, images, nginx site, site, /opt/arena;
#                                                        --purge also /etc/arena, /var/lib/arena, the arena user, its cert
#   scripts/arena-vps-deploy.sh --only gateway|bridge|relay|host   rebuild + recreate ONE container from the current commit:
#                                                        no site upload, no nginx change; compose.env pins that service
#                                                        with ARENA_<SVC>_TAG, the others keep their images and stay up
#   --dry-run prints every local command and the remote scripts instead of running them.
# Env: ARENA_VPS_ENV (default ~/.config/fall-rush/vps.env: VPS_IP, SSH_KEY = a key path; never printed)
#      ARENA_UNITY_DIR / ARENA_TWOD_DIR (the 3D WebGL + 2D builds for the site), ARENA_APK (optional; no APK = the
#      landing says "not published yet"), ARENA_CARGO_JOBS (default 1).
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
DRY=0 MODE=deploy PURGE=0 ONLY=""
while [ $# -gt 0 ]; do
  a="$1"; shift
  case "$a" in
    --only) ONLY="${1:-}"; shift; case "$ONLY" in gateway|bridge|relay|host) ;; *) echo "--only gateway|bridge|relay|host" >&2; exit 2;; esac ;;
    --dry-run) DRY=1 ;;
    --rollback) MODE=rollback ;;
    --purge) PURGE=1 ;;
    --check) MODE=check ;;
    --site) MODE=site ;;
    *) echo "usage: $0 [--dry-run] [--check] [--site] [--only gateway|bridge|relay|host] [--rollback [--purge]]" >&2; exit 2 ;;
  esac
done

ENV_FILE=${ARENA_VPS_ENV:-$HOME/.config/fall-rush/vps.env}
[ -f "$ENV_FILE" ] || { echo "missing $ENV_FILE (VPS_IP, SSH_KEY)" >&2; exit 2; }
set -a; . "$ENV_FILE"; set +a
: "${VPS_IP:?VPS_IP not set in $ENV_FILE}" "${SSH_KEY:?SSH_KEY not set in $ENV_FILE}"
SSH=(ssh -o BatchMode=yes -o ConnectTimeout=20 -i "$SSH_KEY" "root@$VPS_IP")

TAG=$(git -C "$ROOT" rev-parse --short=12 HEAD)
if { [ "$MODE" = deploy ] || [ "$MODE" = site ]; } && [ -n "$(git -C "$ROOT" status --porcelain -- infra/arena scripts services/arena-gateway/src crates tools/arena-bridge/src tools/mobile-relay packages/chain/src maps tools/keeper tools/chain-worker docs/arena/interfaces)" ]; then
  echo "uncommitted changes in the deployed paths: commit first (the release dir is named after the commit)" >&2
  [ "$DRY" = 1 ] || exit 2
fi
REL=/opt/arena/releases/$TAG
WORK=$(mktemp -d "${TMPDIR:-/tmp}/arena-vps.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

run() { if [ "$DRY" = 1 ]; then printf '+ %s\n' "$*"; else "$@"; fi; }
# remote <phase>: runs the phase of the remote script below on the VPS as root (dry run: prints it)
remote() {
  if [ "$DRY" = 1 ]; then
    printf '+ ssh root@<VPS_IP> PHASE=%s TAG=%s PURGE=%s ONLY=%s bash -c <<REMOTE\n' "$1" "$TAG" "$PURGE" "$ONLY"
    sed -n "/^# >>> $1\$/,/^# <<< $1\$/p" "$WORK/remote.sh"; echo "REMOTE"
  else
    # the script travels as an argument, not on stdin, so docker / curl inside it can never swallow the rest of it
    "${SSH[@]}" "PHASE=$1 TAG=$TAG PURGE=$PURGE ONLY=$ONLY CARGO_JOBS=${ARENA_CARGO_JOBS:-1} LANDING_B64=${LANDING_B64:-} UNITY_B64=${UNITY_B64:-} bash -c $(printf '%q' "$(cat "$WORK/remote.sh")")" < /dev/null
  fi
}

cat > "$WORK/remote.sh" <<'REMOTE'
set -euo pipefail
REL=/opt/arena/releases/$TAG
APP_HOST=app.fallrush.fun
AV=/etc/nginx/sites-available/arena-${APP_HOST}.conf
EN=/etc/nginx/sites-enabled/zz-arena-${APP_HOST}.conf
CONTAINERS="arena-gateway arena-bridge arena-relay arena-host"
say() { printf '[arena-vps] %s\n' "$*"; }

# every server_name of the OTHER enabled sites, then ours: "<name> http=<code> https=<code>" (HEAD via loopback)
check_hosts() {
  local names n h s
  names=$( (grep -h 'server_name' /etc/nginx/sites-enabled/* /etc/nginx/conf.d/*.conf 2>/dev/null || true) | sed 's/#.*//; s/server_name//; s/;//' | tr ' ' '\n' | grep -v '^$' | sort -u)
  for n in $names _default_ app.fallrush.fun; do
    if [ "$n" = _default_ ]; then
      h=$(curl -sI -o /dev/null -m 10 -w '%{http_code}' http://127.0.0.1/ || true)
      s=$(curl -skI -o /dev/null -m 10 -w '%{http_code}' https://127.0.0.1/ || true)
    else
      h=$(curl -sI -o /dev/null -m 10 -w '%{http_code}' -H "Host: $n" http://127.0.0.1/ || true)
      s=$(curl -skI -o /dev/null -m 10 -w '%{http_code}' --resolve "$n:443:127.0.0.1" "https://$n/" || true)
    fi
    printf '%-40s http=%s https=%s\n' "$n" "$h" "$s"
  done
}

nginx_remove_ours() {
  rm -f "$EN" "$AV"
}

# >>> check
if [ "$PHASE" = check ]; then check_hosts; fi
# <<< check

# >>> prep
if [ "$PHASE" = prep ]; then
  # refuse to share: our ports must be free or already held by our own containers
  for p in 8790 8791 8788 8792; do
    if ss -ltnH "sport = :$p" | grep -q . && ! docker ps --format '{{.Names}}' | grep -Eqx 'arena-(gateway|bridge|relay|host)'; then
      say "port $p is taken by something that is not Arena: stopping"; exit 3
    fi
  done
  # refuse if another enabled site already claims app.fallrush.fun
  if grep -ls 'server_name[^;]*\bapp\.fallrush\.fun\b' /etc/nginx/sites-enabled/* /etc/nginx/conf.d/*.conf 2>/dev/null | grep -vx "$EN" | grep -q .; then
    say "another nginx site already names $APP_HOST - stopping"; exit 3
  fi
  id arena >/dev/null 2>&1 || useradd --system --home-dir /var/lib/arena --no-create-home --shell /usr/sbin/nologin arena
  install -d -o root -g root -m 0755 /opt/arena /opt/arena/releases /var/lib/arena
  install -d -o arena -g arena -m 0700 /var/lib/arena/gateway /var/lib/arena/bridge /var/lib/arena/host
  install -d -o root -g root -m 0700 /etc/arena
  install -d -o arena -g arena -m 0700 /etc/arena/keys
  install -d -o root -g root -m 0755 /var/www/arena-app
  install -d -o root -g root -m 0755 "$REL"
  # secrets: generated here once, 0600 root, never printed, never in the repo or an image. MOCK phase values.
  umask 077
  if [ ! -f /etc/arena/gateway.env ] && [ ! -f /etc/arena/bridge.env ]; then
    BT=$(openssl rand -hex 24)
    {
      echo "# /etc/arena/gateway.env (0600 root; compose env_file). Written by scripts/arena-vps-deploy.sh, MOCK phase."
      echo "# Names: infra/arena/env/gateway.env.example. After the devnet deploy: ARENA_CHAIN=bridge + the FIN-01 claim key."
      echo "ARENA_CHAIN=mock"
      echo "ARENA_PUBLIC_URL=https://app.fallrush.fun"
      echo "ARENA_SALT_KEY=$(openssl rand -hex 32)"
      echo "ARENA_SERVICE_TOKEN=$(openssl rand -hex 24)"
      echo "ARENA_TOKEN_SECRET=$(openssl rand -hex 24)"
      echo "ARENA_BRIDGE_TOKEN=$BT"
    } > /etc/arena/gateway.env
    {
      echo "# /etc/arena/bridge.env (0600 root; compose env_file). Written by scripts/arena-vps-deploy.sh, MOCK phase"
      echo "# (the bridge runs --emulator: no keys, no RPC). Devnet: infra/arena/env/bridge.env.example, key PATHS under"
      echo "# /etc/arena/keys (0600 arena, mounted read-only)."
      echo "ARENA_BRIDGE_TOKEN=$BT"
    } > /etc/arena/bridge.env
    unset BT
    say "wrote /etc/arena/gateway.env and /etc/arena/bridge.env (0600 root, values not shown)"
  elif [ ! -f /etc/arena/gateway.env ] || [ ! -f /etc/arena/bridge.env ]; then
    say "only one of /etc/arena/{gateway,bridge}.env exists: fix by hand (they share ARENA_BRIDGE_TOKEN)"; exit 3
  else
    say "keeping the existing /etc/arena/*.env"
  fi
  chmod 0600 /etc/arena/gateway.env /etc/arena/bridge.env
  say "check before:"; check_hosts | tee /opt/arena/check-before.txt
fi
# <<< prep

# >>> install
if [ "$PHASE" = install ]; then
  ln -sfn "$REL" /opt/arena/current
  # G4: the relay's env (ARENA_RELAY_FUND_FROM, empty = gas tank off) and its own key folder (relay-gas.json only)
  install -d -o arena -g arena -m 0700 /etc/arena/relay-keys
  [ -f /etc/arena/relay.env ] || install -o root -g root -m 0600 /dev/null /etc/arena/relay.env
  # A12 lobby host: its env (empty = HOST_ENABLE unset = off) and its state dir (daily count, run logs)
  [ -f /etc/arena/host.env ] || install -o root -g root -m 0600 /dev/null /etc/arena/host.env
  install -d -o arena -g arena -m 0700 /var/lib/arena/host
  install -o root -g root -m 0644 "$REL/infra/arena/vps/relay-chain.json" /etc/arena/relay-chain.json
  # compose.env: not secret. Keep an operator's ARENA_BRIDGE_MODE (empty = the real bridge after the devnet deploy).
  MODE_LINE="ARENA_BRIDGE_MODE=--emulator"
  [ -f /opt/arena/compose.env ] && grep -q '^ARENA_BRIDGE_MODE=' /opt/arena/compose.env && MODE_LINE=$(grep '^ARENA_BRIDGE_MODE=' /opt/arena/compose.env)
  printf 'ARENA_UID=%s\nARENA_GID=%s\nARENA_TAG=%s\n%s\n' "$(id -u arena)" "$(id -g arena)" "$TAG" "$MODE_LINE" > /opt/arena/compose.env
  chmod 0644 /opt/arena/compose.env
  # images: built here, one at a time, lowest CPU priority (the Dockerfiles also nice their compile steps)
  for svc in gateway bridge relay host; do
    if docker image inspect "arena-$svc:$TAG" >/dev/null 2>&1; then say "image arena-$svc:$TAG exists"; continue; fi
    say "building arena-$svc:$TAG"
    ( cd "$REL" && nice -n 19 docker build --build-arg CARGO_JOBS="${CARGO_JOBS:-1}" -f "infra/arena/vps/Dockerfile.$svc" -t "arena-$svc:$TAG" . )
  done
  docker compose -p arena --env-file /opt/arena/compose.env -f "$REL/infra/arena/vps/docker-compose.yml" up -d
  # nginx: our one file + one symlink. A certbot-managed copy (TLS lines added) is never overwritten.
  NEW_AV=0 NEW_EN=0 BAK=""
  if [ -f "$AV" ] && grep -q 'managed by Certbot' "$AV"; then
    if ! diff -q <(grep -v 'managed by Certbot' "$AV") "$REL/infra/arena/vps/nginx-arena-app.conf" >/dev/null 2>&1; then
      say "NOTE: $AV is certbot-managed and differs from the repo copy; left as is (merge by hand)"
    fi
  else
    if [ -f "$AV" ]; then BAK=$(mktemp); cp -p "$AV" "$BAK"; else NEW_AV=1; fi
    install -o root -g root -m 0644 "$REL/infra/arena/vps/nginx-arena-app.conf" "$AV"
  fi
  [ -L "$EN" ] || { ln -s "$AV" "$EN"; NEW_EN=1; }
  if ! nginx -t 2>&1; then
    say "nginx -t FAILED: removing only our change, not reloading"
    if [ -n "$BAK" ]; then cp -p "$BAK" "$AV"; else [ "$NEW_AV" = 1 ] && rm -f "$AV"; fi
    [ "$NEW_EN" = 1 ] && rm -f "$EN"
    nginx -t 2>&1 || true
    exit 4
  fi
  systemctl reload nginx
  sleep 2
  say "gateway: $(curl -s -m 10 http://127.0.0.1:8790/healthz || echo DOWN)"
  say "bridge:  $(curl -s -m 10 http://127.0.0.1:8791/healthz || echo DOWN)"
  say "relay:   $(curl -s -m 10 http://127.0.0.1:8788/status | head -c 80 || echo DOWN)"
  say "host:    $(curl -s -m 10 http://127.0.0.1:8792/status | head -c 160 || echo DOWN)"
  say "site:    $(curl -sI -m 10 -H 'Host: app.fallrush.fun' http://127.0.0.1/ | head -1)"
  say "check after:"; check_hosts | tee /opt/arena/check-after.txt
  # compare everything but our own host
  if diff <(grep -v '^app\.fallrush\.fun ' /opt/arena/check-before.txt) <(grep -v '^app\.fallrush\.fun ' /opt/arena/check-after.txt); then
    say "every other server_name answers as before"
  else
    say "WARNING: another server_name changed status (diff above)"
  fi
  docker ps --filter name=arena- --format '{{.Names}} {{.Status}}'
fi
# <<< install

# >>> install-one
if [ "$PHASE" = install-one ]; then
  svc=$ONLY; U=$(echo "$svc" | tr a-z A-Z)
  ln -sfn "$REL" /opt/arena/current
  # G4: the relay's env (ARENA_RELAY_FUND_FROM, empty = gas tank off) and its own key folder (relay-gas.json only)
  install -d -o arena -g arena -m 0700 /etc/arena/relay-keys
  [ -f /etc/arena/relay.env ] || install -o root -g root -m 0600 /dev/null /etc/arena/relay.env
  # A12 lobby host: its env (empty = off) and its state dir
  [ -f /etc/arena/host.env ] || install -o root -g root -m 0600 /dev/null /etc/arena/host.env
  install -d -o arena -g arena -m 0700 /var/lib/arena/host
  # compose.env: keep ARENA_TAG (the other services' release) and every other line; pin this service to $TAG
  cp -p /opt/arena/compose.env /opt/arena/compose.env.bak
  { grep -v "^ARENA_${U}_TAG=" /opt/arena/compose.env.bak; echo "ARENA_${U}_TAG=$TAG"; } > /opt/arena/compose.env
  chmod 0644 /opt/arena/compose.env
  if docker image inspect "arena-$svc:$TAG" >/dev/null 2>&1; then say "image arena-$svc:$TAG exists"; else
    say "building arena-$svc:$TAG"
    ( cd "$REL" && nice -n 19 docker build --build-arg CARGO_JOBS="${CARGO_JOBS:-1}" -f "infra/arena/vps/Dockerfile.$svc" -t "arena-$svc:$TAG" . )
  fi
  docker ps --format '{{.Names}} {{.Status}}' | grep -v '^arena-' | sort > /opt/arena/others-before.txt
  check_hosts > /opt/arena/check-before.txt
  docker compose -p arena --env-file /opt/arena/compose.env -f "$REL/infra/arena/vps/docker-compose.yml" up -d --no-deps "arena-$svc"
  sleep 5
  say "gateway: $(curl -s -m 10 http://127.0.0.1:8790/healthz || echo DOWN)"
  say "bridge:  $(curl -s -m 10 http://127.0.0.1:8791/healthz || echo DOWN)"
  say "relay:   $(curl -s -m 10 http://127.0.0.1:8788/status | head -c 80 || echo DOWN)"
  say "host:    $(curl -s -m 10 http://127.0.0.1:8792/status | head -c 160 || echo DOWN)"
  check_hosts | tee /opt/arena/check-after.txt
  if diff <(grep -v '^app\.fallrush\.fun ' /opt/arena/check-before.txt) <(grep -v '^app\.fallrush\.fun ' /opt/arena/check-after.txt); then
    say "every other server_name answers as before"; else say "WARNING: another server_name changed status (diff above)"; fi
  docker ps --format '{{.Names}} {{.Status}}' | grep -v '^arena-' | sort > /opt/arena/others-after.txt
  diff <(awk '{print $1}' /opt/arena/others-before.txt) <(awk '{print $1}' /opt/arena/others-after.txt) && say "other containers: same set"
  docker ps --filter name=arena- --format '{{.Names}} {{.Image}} {{.Status}}'
fi
# <<< install-one

# >>> site
# the "arena landing" nginx block (the web/site landing's CSP + routes) into the installed site file, certbot copy
# included: replaced between its markers, or inserted before the first `location / {`. nginx -t, else restore; reload.
if [ "$PHASE" = site ]; then
  [ -f "$AV" ] || { say "$AV missing: run a full deploy first"; exit 3; }
  BLOCK=$(mktemp); printf '%s' "$LANDING_B64" | base64 -d > "$BLOCK"
  grep -q '^    # >>> arena landing' "$BLOCK" || { say "landing block missing"; exit 3; }
  BAK=$(mktemp); cp -p "$AV" "$BAK"
  NEW=$(mktemp)
  BLOCK="$BLOCK" perl -e '
    open(B, $ENV{BLOCK}) or die; local $/; my $b = <B>; close B; $b =~ s/\n*\z/\n/;
    my $f = <STDIN>;
    if ($f =~ s/^    # >>> arena landing.*?^    # <<< arena landing\n/$b/ms) {}
    elsif ($f =~ s/^(    location \/ \{\n)/$b\n$1/m) {}
    else { die "no location / in the site file\n" }
    print $f;' < "$AV" > "$NEW"
  # the "arena unity" block (/Build/: Brotli files with Content-Encoding: br): replaced between its markers, else it
  # replaces the older unmarked `location ^~ /Build/ { ... }` (with its comment line)
  if [ -n "${UNITY_B64:-}" ]; then
    UBLOCK=$(mktemp); printf '%s' "$UNITY_B64" | base64 -d > "$UBLOCK"
    grep -q '^    # >>> arena unity' "$UBLOCK" || { say "unity block missing"; exit 3; }
    NEW2=$(mktemp)
    BLOCK="$UBLOCK" perl -e '
      open(B, $ENV{BLOCK}) or die; local $/; my $b = <B>; close B; $b =~ s/\n*\z/\n/;
      my $f = <STDIN>;
      if ($f =~ s/^    # >>> arena unity.*?^    # <<< arena unity\n/$b/ms) {}
      elsif ($f =~ s/^(?:    # Unity build[^\n]*\n)?    location \^~ \/Build\/ \{\n.*?^    \}\n/$b/ms) {}
      else { die "no /Build/ location in the site file\n" }
      print $f;' < "$NEW" > "$NEW2"
    cat "$NEW2" > "$NEW"
  fi
  if cmp -s "$NEW" "$AV"; then say "nginx: landing + unity blocks already current"
  else
    cat "$NEW" > "$AV"
    if nginx -t 2>&1; then systemctl reload nginx; say "nginx: landing + unity blocks installed, reloaded"
    else cp -p "$BAK" "$AV"; say "nginx -t FAILED: restored $AV, not reloaded"; exit 4; fi
  fi
  say "site:    $(curl -sI -m 10 -H 'Host: app.fallrush.fun' http://127.0.0.1/ | head -1)"
  docker ps --filter name=arena- --format '{{.Names}} {{.Status}}'
fi
# <<< site

# >>> rollback
if [ "$PHASE" = rollback ]; then
  # only Arena's containers (by exact name), images (by repository), nginx file + symlink, site and sources
  for c in $CONTAINERS; do docker rm -f "$c" >/dev/null 2>&1 && say "removed container $c" || true; done
  docker images --format '{{.Repository}}:{{.Tag}}' | grep -E '^arena-(gateway|bridge|relay|host):' | xargs -r docker rmi || true
  if [ -e "$EN" ] || [ -e "$AV" ]; then
    BAK=$(mktemp -d); [ -e "$AV" ] && cp -p "$AV" "$BAK/av"
    nginx_remove_ours
    if nginx -t 2>&1; then systemctl reload nginx; say "nginx site removed, reloaded"
    else
      say "nginx -t failed after removing our site (not ours to fix): restoring our files, not reloading"
      [ -e "$BAK/av" ] && cp -p "$BAK/av" "$AV" && ln -sfn "$AV" "$EN"; exit 4
    fi
  fi
  rm -rf /var/www/arena-app /var/www/arena-app.new /opt/arena
  if [ "$PURGE" = 1 ]; then
    rm -rf /etc/arena /var/lib/arena /var/log/nginx/arena-app.*
    if certbot certificates 2>/dev/null | grep -q 'Certificate Name: app.fallrush.fun$'; then certbot delete --non-interactive --cert-name app.fallrush.fun; fi
    id arena >/dev/null 2>&1 && userdel arena
    say "purged /etc/arena, /var/lib/arena, the arena user and its certificate"
  else
    say "kept /etc/arena (secrets), /var/lib/arena (state) and the arena user (--purge removes them)"
  fi
fi
# <<< rollback
REMOTE

# the A12 lobby host's image (infra/arena/vps/Dockerfile.host): the keeper files it runs, nothing else of tools/keeper
HOST_SRC=(tools/keeper/package.json tools/keeper/lib.ts tools/keeper/run.ts tools/keeper/host.ts tools/keeper/host-policy.ts
  tools/keeper/cusample.ts tools/keeper/crank.ts tools/keeper/econ.ts tools/chain-worker/worker.ts docs/arena/interfaces/fall_rush_arena.json)

case "$MODE" in
  check) remote check ;;
  site)
    # the static site only: built here, swapped in whole; the running containers (and any match) are not touched
    UNITY=${ARENA_UNITY_DIR:-$ROOT/client-unity/Builds/WebGLSpectate}
    TWOD=${ARENA_TWOD_DIR:-$ROOT/web/app/src/pages/arena/dist}
    run node "$ROOT/infra/arena/site/build-site.mjs" --out "$WORK/site" --unity "$UNITY" --twod "$TWOD" --apk "${ARENA_APK:-/nonexistent/no-apk}" --build "$TAG"
    UNTAR="tar -x --no-same-owner --warning=no-unknown-keyword -f -"
    if [ "$DRY" = 1 ]; then
      echo "+ COPYFILE_DISABLE=1 tar -C $WORK/site -c --no-mac-metadata -f - . | ssh root@<VPS_IP> '... mv /var/www/arena-app.new /var/www/arena-app'"
    else
      COPYFILE_DISABLE=1 tar -C "$WORK/site" -c --no-mac-metadata -f - . \
        | "${SSH[@]}" "rm -rf /var/www/arena-app.new && mkdir -m 755 /var/www/arena-app.new && cd /var/www/arena-app.new && $UNTAR && chmod -R u=rwX,go=rX . && rm -rf /var/www/arena-app.old && mv /var/www/arena-app /var/www/arena-app.old && mv /var/www/arena-app.new /var/www/arena-app && rm -rf /var/www/arena-app.old"
    fi
    LANDING_B64=$(sed -n '/^    # >>> arena landing/,/^    # <<< arena landing/p' "$ROOT/infra/arena/vps/nginx-arena-app.conf" | base64 | tr -d '\n')
    UNITY_B64=$(sed -n '/^    # >>> arena unity/,/^    # <<< arena unity/p' "$ROOT/infra/arena/vps/nginx-arena-app.conf" | base64 | tr -d '\n')
    remote site
    ;;
  rollback) remote rollback ;;
  deploy)
    if [ -n "$ONLY" ]; then
      # one service: its sources into the release dir, its image, its container. No site, no nginx.
      SRC1=(crates maps services/arena-gateway/Cargo.toml services/arena-gateway/Cargo.lock services/arena-gateway/src
        tools/arena-bridge/package.json tools/arena-bridge/pnpm-lock.yaml tools/arena-bridge/src tools/arena-bridge/test/fixtures/r4-local-m1-24.bin
        packages/chain/package.json packages/chain/src/p2.ts packages/chain/src/session.ts packages/chain/src/wire.ts
        packages/chain/src/b58.ts packages/chain/src/config.ts tools/chain-emulator/src/ws.mjs tools/p3/chain-relay.mjs
        client-unity/Assets/StreamingAssets/fallrush-chain.js tools/mobile-relay/relay.mjs infra/arena/vps "${HOST_SRC[@]}")
      UNTAR1="tar -x --no-same-owner --warning=no-unknown-keyword -f -"
      if [ "$DRY" = 1 ]; then echo "+ tar … ${SRC1[*]} | ssh root@<VPS_IP> 'install -d $REL && cd $REL && $UNTAR1'"; else
        COPYFILE_DISABLE=1 tar -C "$ROOT" -c --no-mac-metadata --exclude target --exclude node_modules -f - "${SRC1[@]}" \
          | "${SSH[@]}" "install -d -m 0755 '$REL' && cd '$REL' && $UNTAR1 && chmod -R u=rwX,go=rX ."
      fi
      remote install-one
      exit 0
    fi
    # 1. the static site (infra/arena/site/build-site.mjs), built here
    UNITY=${ARENA_UNITY_DIR:-$ROOT/client-unity/Builds/WebGLSpectate}
    TWOD=${ARENA_TWOD_DIR:-$ROOT/web/app/src/pages/arena/dist}
    run node "$ROOT/infra/arena/site/build-site.mjs" --out "$WORK/site" --unity "$UNITY" --twod "$TWOD" --apk "${ARENA_APK:-/nonexistent/no-apk}" --build "$TAG"
    # 2. user, dirs, secrets (once), the "before" check
    remote prep
    # 3. only the sources the three images need (no target/, state/, node_modules, secrets), streamed as tar (the
    #    macOS openrsync lacks --chown); the release dir is per commit. The site replaces /var/www/arena-app whole.
    SRC=(crates maps services/arena-gateway/Cargo.toml services/arena-gateway/Cargo.lock services/arena-gateway/src
      tools/arena-bridge/package.json tools/arena-bridge/pnpm-lock.yaml tools/arena-bridge/src tools/arena-bridge/test/fixtures/r4-local-m1-24.bin
      packages/chain/package.json packages/chain/src/p2.ts packages/chain/src/session.ts packages/chain/src/wire.ts
      packages/chain/src/b58.ts packages/chain/src/config.ts tools/chain-emulator/src/ws.mjs tools/p3/chain-relay.mjs
      client-unity/Assets/StreamingAssets/fallrush-chain.js tools/mobile-relay/relay.mjs infra/arena/vps "${HOST_SRC[@]}")
    UNTAR="tar -x --no-same-owner --warning=no-unknown-keyword -f -"
    if [ "$DRY" = 1 ]; then
      echo "+ COPYFILE_DISABLE=1 tar -C $ROOT -c --no-mac-metadata --exclude target --exclude node_modules -f - ${SRC[*]} | ssh root@<VPS_IP> 'cd $REL && $UNTAR && chmod -R u=rwX,go=rX .'"
      echo "+ COPYFILE_DISABLE=1 tar -C $WORK/site -c --no-mac-metadata -f - . | ssh root@<VPS_IP> 'rm -rf /var/www/arena-app.new && mkdir -m 755 /var/www/arena-app.new && cd /var/www/arena-app.new && $UNTAR && chmod -R u=rwX,go=rX . && rm -rf /var/www/arena-app && mv /var/www/arena-app.new /var/www/arena-app'"
    else
      COPYFILE_DISABLE=1 tar -C "$ROOT" -c --no-mac-metadata --exclude target --exclude node_modules -f - "${SRC[@]}" \
        | "${SSH[@]}" "cd '$REL' && $UNTAR && chmod -R u=rwX,go=rX ."
      COPYFILE_DISABLE=1 tar -C "$WORK/site" -c --no-mac-metadata -f - . \
        | "${SSH[@]}" "rm -rf /var/www/arena-app.new && mkdir -m 755 /var/www/arena-app.new && cd /var/www/arena-app.new && $UNTAR && chmod -R u=rwX,go=rX . && rm -rf /var/www/arena-app && mv /var/www/arena-app.new /var/www/arena-app"
    fi
    # 4. images (one at a time), containers, nginx (nginx -t, then reload), checks
    remote install
    [ "$DRY" = 1 ] || echo "DNS: $(dig +short app.fallrush.fun A | tr '\n' ' ') (VPS ${VPS_IP%%.*}.x.x.x)"
    ;;
esac
