#!/usr/bin/env bash
# w6-lock.sh: takes the SAME heavy lock as scripts/heavy-lock.sh (/tmp/fallrush-heavy.lock: pid, label, since; stale
# locks removed; released on exit), so W6's Unity jobs still take turns with every other session. The one difference:
# it counts as blockers only REAL heavy processes (matched on the executable path), not any process whose command line
# merely contains "mb-stack" or the Unity path (heavy-lock.sh's unanchored match deadlocks when a waiting script embeds
# those words: 28 Nov, every waiter blocked with nothing running).
#   bash tools/arena-frames/w6-lock.sh <label> -- <command...>
set -uo pipefail
LOCK=/tmp/fallrush-heavy.lock
LABEL="${1:?label required}"; shift
[ "${1:-}" = "--" ] && shift
[ $# -gt 0 ] || { echo "usage: w6-lock.sh <label> -- <command...>"; exit 2; }

# real heavy processes: the executable itself (first word of the command line), as heavy-lock.sh intends
REAL_RE='^(/[^ ]*/)?(Unity|mb-stack|mb-test-validator|solana-test-validator|ephemeral-validator|query-filtering-service|vrf-oracle)( |$)|^/Applications/[^ ]*/Unity\.app/Contents/MacOS/Unity( |$)|^[^ ]*node [^ ]*/(mb-stack|mbTestValidator\.js|ephemeralValidator\.js|queryFilteringService\.js)( |$)|^[^ ]*node [^ ]*(m4-qa|m4-soak|g47-webgl-measure|g47-qa-all)'
blockers() { ps -axo pid=,command= | sed 's/^ *[0-9]* //' | grep -E "$REAL_RE" | grep -v -E '^(bash|zsh|sh|grep|ugrep|pgrep|sed) ' || true; }
holder_alive() { [ -f "$LOCK/pid" ] && kill -0 "$(cat "$LOCK/pid")" 2>/dev/null; }

waited=0
while :; do
  if [ -d "$LOCK" ] && ! holder_alive; then
    echo "w6-lock: removing stale lock ($(cat "$LOCK/label" 2>/dev/null))"; rm -rf "$LOCK"
  fi
  b="$(blockers)"
  if [ -z "$b" ] && mkdir "$LOCK" 2>/dev/null; then
    echo $$ > "$LOCK/pid"; echo "$LABEL" > "$LOCK/label"; date -u +%FT%TZ > "$LOCK/since"
    break
  fi
  if [ $((waited % 300)) -eq 0 ]; then
    echo "w6-lock: waiting ($LABEL) — holder: $(cat "$LOCK/label" 2>/dev/null || echo none); blockers: $(echo "${b:-none}" | cut -c1-120 | head -3)"
  fi
  sleep 15; waited=$((waited + 15))
done
trap 'rm -rf "$LOCK"' EXIT INT TERM
echo "w6-lock: acquired ($LABEL) after ${waited}s"
"$@"
