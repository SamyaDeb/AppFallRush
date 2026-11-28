#!/usr/bin/env bash
# infra/arena/arena-health.sh: one pass over the Arena services on this host (loopback only; no secrets, no auth
# headers). Exit 0 = all up; 1 = at least one down (the line says which). Run by arena-health.timer.
#   gateway  GET 127.0.0.1:8790/healthz   bridge  GET 127.0.0.1:8791/healthz   relay  GET 127.0.0.1:8788/status
# Optional: ARENA_PUBLIC_HEALTH_URL (e.g. https://app.fallrush.fun/healthz) checks the TLS path too.
set -uo pipefail
fail=0
check() {
  local name=$1 url=$2 code
  code=$(curl -s -o /dev/null -m 5 -w '%{http_code}' "$url") || code=000
  if [ "$code" = 200 ]; then echo "$(date -u +%FT%TZ) ok   $name"; else echo "$(date -u +%FT%TZ) DOWN $name ($url -> $code)"; fail=1; fi
}
check gateway http://127.0.0.1:8790/healthz
check bridge  http://127.0.0.1:8791/healthz
if systemctl is-enabled --quiet arena-relay.service 2>/dev/null; then check relay http://127.0.0.1:8788/status; fi
[ -n "${ARENA_PUBLIC_HEALTH_URL:-}" ] && check public "$ARENA_PUBLIC_HEALTH_URL"
exit $fail
