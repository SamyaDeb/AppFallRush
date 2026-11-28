#!/usr/bin/env bash
# check-hosts.sh (H0 + FIN-07): fallrush.fun is the separate live Fall Rush game. The one exception is our own host,
# exactly app.fallrush.fun (FIN-07, Akash: the Arena's own VPS): a line may name it, and nothing else on fallrush.fun.
# Fails if a tracked or untracked (not ignored) file outside docs/ and outside the allowlist below has a line that still
# names fallrush.fun (any case) once exact app.fallrush.fun mentions are removed (so the apex, www., x.app.fallrush.fun,
# app.fallrush.fun.<x> all fail). Each allowlisted file is either (a) a deny-list / guard that REFUSES fallrush.fun (or
# its test), or (b) about the live game itself. docs/arena/*.md (not prompts/, proof, archive) is scanned line by line
# the same way: each other hit must contain a pinned phrase below.
# Also runs the shell guard in tools/mobile-relay/local-arena.sh against temp files (it has no other test).
#   bash scripts/check-hosts.sh          (run by scripts/light-suites.sh hosts)
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

ALLOW=(
  # (a) guards that refuse fallrush.fun, and their tests
  scripts/check-hosts.sh
  services/arena-gateway/src/config.rs                     # LIVE_DOMAIN: check_hosts refuses it (tests/hosts.rs)
  services/arena-gateway/tests/hosts.rs
  services/arena-gateway/.env.example                      # "never fallrush.fun" note on ARENA_BYTE_WATCH_URL
  infra/arena/env/gateway.env.example
  infra/arena/Caddyfile                                    # "never fallrush.fun" (M-7 picks our domains)
  infra/arena/README.md
  infra/arena/systemd/arena-relay.service
  tools/arena-bridge/src/app.ts                            # refuses mainnet / fallrush.fun RPCs
  tools/arena-bridge/test/devnet-switch.test.ts
  tools/arena-bridge/test/fixtures/a6-dry-run.txt
  scripts/a6-devnet.sh                                     # refuses fallrush.fun RPCs
  tools/arena-frames/deploy/nginx-arena.conf               # "NOT fallrush.fun" (SERVER_NAME is a placeholder)
  infra/arena/site/build-site.mjs                          # checkGateway: refuses every fallrush.fun gateway but app.
  infra/arena/site/build-site.test.mjs
  tools/mobile-relay/relay.mjs                             # refuseConfig (MD-09)
  tools/mobile-relay/relay.test.mjs
  tools/mobile-relay/local-arena.sh                        # guard() (MD-09, exercised below)
  tools/mobile-relay/Dockerfile                            # comment: the relay refuses fallrush.fun configs
  tools/fullchain/load.ts                                  # refuses the live arenas 2 / 3
  web/app/src/pages/arena/viewmode.test.ts                 # Arena pages carry no fallrush.fun links
  client-unity/Assets/_Game/Scripts/Mobile/Core/LiveGuard.cs
  client-unity/Assets/_Game/Scripts/Mobile/Net/MobileChainConfig.cs
  client-unity/Assets/_Game/Scripts/Mobile/Net/PhoneRpc.cs
  client-unity/Assets/_Game/Scripts/Mobile/Tests/ArenaWatchTests.cs
  client-unity/Assets/_Game/Scripts/Mobile/Tests/LiveGuardTests.cs
  client-unity/Assets/_Game/Scripts/Mobile/Tests/MobileDeepLinkTests.cs
  client-unity/Assets/_Game/Scripts/Mobile/Tests/MobileSecurityTests.cs
  # (b) the live Fall Rush game: its site, deploys, ops scripts, proof tools, NFT metadata, Unity WebGL invite links
  README.md PROJECT_STATUS.md PROOF.md
  client-unity/Assets/_Game/Scripts/Client/WebShare.cs
  infra/prod/fallrush-p5.conf infra/prod/nginx-web.conf
  scripts/beta-load.sh scripts/dz-vps-web.sh scripts/fc-vps-deploy.sh scripts/front-deploy.sh scripts/landing-deploy-cf.sh
  scripts/p5-deploy-quick.sh scripts/p5-deploy.sh scripts/sm-vps-web.sh scripts/sub-vps-deploy.sh
  tools/fullchain/input-health.py tools/fullchain/jump-health.py tools/local/smooth-local.mjs
  tools/p7/og-image.py tools/p7/proof-links.ts tools/p7/proof-md.mjs tools/p7/replay-check.mjs
  web/app/index.html web/app/src/lib/card.ts web/app/src/main.ts web/app/src/style.css
  web/app/public/nft/common.json web/app/public/nft/crown.json web/app/public/nft/epic.json
  web/app/public/nft/legendary.json web/app/public/nft/rare.json web/app/public/nft/trophy.json
  web/front-worker/src/worker.js web/front-worker/wrangler.toml
  web/site/README.md web/site/src/lib/links.ts web/waitlist-worker/wrangler.toml
)

# FIN-07: drop exact mentions of our host (not part of a longer host name, no port / user info), keep everything else
strip_app() { perl -pe 's{(?<![A-Za-z0-9.\@-])app\.fallrush\.fun(?![A-Za-z0-9:\@-]|\.[A-Za-z0-9])}{}gi'; }

fail=0
# the stripper itself: exact host passes, any other fallrush.fun host stays
for ok in 'https://app.fallrush.fun' 'wss://APP.fallrush.fun/relay' '`app.fallrush.fun`' 'app.fallrush.fun.'; do
  printf '%s\n' "$ok" | strip_app | grep -qi 'fallrush\.fun' && { echo "check-hosts: strip_app kept $ok"; fail=1; }
done
for bad in 'https://fallrush.fun' 'www.fallrush.fun' 'x.app.fallrush.fun' 'app.fallrush.fun.evil.example' 'appfallrush.fun.fallrush.fun' \
  'https://u@app.fallrush.fun' 'app.fallrush.fun:8443' 'app.fallrush.fun and gs1.fallrush.fun'; do
  printf '%s\n' "$bad" | strip_app | grep -qi 'fallrush\.fun' || { echo "check-hosts: strip_app let $bad through"; fail=1; }
done

hits=$(git grep -l -i --untracked -e 'fallrush\.fun' -- . ':!docs/' 2>/dev/null | sort)
appn=0
for f in $hits; do
  ok=0
  for a in "${ALLOW[@]}"; do [ "$f" = "$a" ] && { ok=1; break; }; done
  [ $ok = 1 ] && continue
  left=$(git grep -h -n -i --untracked -e 'fallrush\.fun' -- "$f" | strip_app | grep -i 'fallrush\.fun')
  if [ -n "$left" ]; then
    echo "check-hosts: $f names a fallrush.fun host other than app.fallrush.fun (the live game). Use our host or config;"
    printf '%s\n' "$left" | head -5 | sed 's/^/    /'
    fail=1
  else
    appn=$((appn + 1))
  fi
done

# docs/arena/*.md: a line naming fallrush.fun (other than exactly app.fallrush.fun) must be about the live game or a
# "never" rule (file|pinned phrase)
DOC_ALLOW=(
  "docs/arena/00-INDEX.md|built for MagicBlock Solana Blitz V10 (fallrush.fun)"
  "docs/arena/00-INDEX.md|The Blitz deployment (fallrush.fun,"
  "docs/arena/02-ARCHITECTURE.md|never fallrush.fun"
  "docs/arena/02-ARCHITECTURE.md|the live game's web app on fallrush.fun is untouched"
  "docs/arena/02-ARCHITECTURE.md|The Blitz stack (gs1–gs3, keeper, \`fallrush.fun/play\`) keeps running, untouched."
  "docs/arena/08-SPECTATOR.md|never fallrush.fun"
  "docs/arena/12-SECURITY-OPS-DEPLOY.md|never fallrush.fun"
  "docs/arena/18-PHASE-PLAN.md|The MagicBlock game stays untouched.** \`~/Downloads/FallRush\` (fallrush.fun"
  "docs/arena/18-PHASE-PLAN.md|live at fallrush.fun."
  "docs/arena/19-REMAINING-PLAN.md|subdomain (never fallrush.fun)"
  "docs/arena/MANUAL-TASKS.md|Choose a subdomain that is **not** fallrush.fun"
  "docs/arena/STATUS.md|H0: fallrush.fun"
  "docs/arena/20-LAUNCH-PLAN.md|reverses hard rule 1** (\"nothing of ours on fallrush.fun\""
  "docs/arena/20-LAUNCH-PLAN.md|(every other fallrush.fun host stays refused)"
)
docn=0
while IFS= read -r hit; do
  [ -n "$hit" ] || continue
  f="${hit%%:*}"; rest="${hit#*:}"; line="${rest#*:}"; ok=0
  printf '%s\n' "$line" | strip_app | grep -qi 'fallrush\.fun' || ok=1
  for e in "${DOC_ALLOW[@]}"; do
    [ "${e%%|*}" = "$f" ] && [[ "$line" == *"${e#*|}"* ]] && { ok=1; break; }
  done
  docn=$((docn + 1))
  [ $ok = 1 ] || { echo "check-hosts: ${hit:0:200}"; echo "    a doc line presents fallrush.fun as ours: use our subdomain (M-7) / arena.example.invalid"; fail=1; }
done < <(git grep -n -i --untracked -e 'fallrush\.fun' -- 'docs/arena/*.md' ':!docs/arena/*/*' 2>/dev/null)

# the local-arena.sh guard refuses a file naming fallrush.fun (any case) and passes a clean one
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
printf '{"rpc":"http://127.0.0.1:8899"}\n' >"$T/ok.json"; printf '{"relay":"wss://app.fallrush.fun/relay"}\n' >"$T/app.json"
G="$(sed -n -e '/^LIVE_ID=/p' -e '/^die() /p' -e '/^guard() {/,/^}/p' tools/mobile-relay/local-arena.sh)"
for g in ok app; do
  if ! (eval "$G"; guard "$T/$g.json") >/dev/null 2>&1; then echo "check-hosts: local-arena.sh guard refused $g.json"; fail=1; fi
done
gn=2
for bad in 'https://ER.FallRush.Fun' 'https://fallrush.fun' 'wss://www.fallrush.fun' 'wss://x.app.fallrush.fun/relay' 'ws://app.fallrush.fun/relay' 'https://app.fallrush.fun.evil.example'; do
  printf '{"rpc":"%s"}\n' "$bad" >"$T/bad.json"; gn=$((gn + 1))
  if (eval "$G"; guard "$T/bad.json") >/dev/null 2>&1; then echo "check-hosts: local-arena.sh guard let $bad through"; fail=1; fi
done

n=$(printf '%s\n' "$hits" | grep -c .)
[ $fail = 0 ] && echo "check-hosts: OK ($((n - appn)) allowlisted files name fallrush.fun; $appn files name only app.fallrush.fun; $docn docs/arena lines checked; local-arena guard $gn/$gn)" || exit 1
