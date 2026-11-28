#!/usr/bin/env bash
# sbf-frame-check.sh: the sBPF compiler warns "A function call in method X overwrites values in the frame" (stack
# frame > 4 KB: undefined behaviour IF X runs on chain). Fails if any warned method is linked into the program.
#   scripts/sbf-frame-check.sh <cargo build-sbf log> <unstripped .so (target/sbpf-solana-solana/release/deps/*.so)>
# Today (Phase B step 5, docs/proof/A7-merge.md §3): two warned methods, rush_core::world::drops_case and
# rush_core::bots::intent::intents_case, host-only vector wrappers (callers: rush-core vectors.rs, rush-sim), not linked.
set -euo pipefail
LOG="${1:?build log}"; SO="${2:?unstripped .so}"
OD="${OBJDUMP:-$(ls ~/.cache/solana/v*/platform-tools/llvm/bin/llvm-objdump 2>/dev/null | tail -1)}"
[ -x "$OD" ] || { echo "sbf-frame-check: llvm-objdump (platform-tools) not found; set OBJDUMP"; exit 2; }
warned=$(grep -oE 'in method [^ ]+ overwrites' "$LOG" | awk '{print $3}' | sort -u || true)
syms=$("$OD" -t "$SO" | awk '$3=="F" || $4==".text" {print $NF}')
[ -n "$syms" ] || { echo "sbf-frame-check: no symbols in $SO (stripped? use the deps/ copy)"; exit 2; }
bad=0
for m in $warned; do
  if grep -qxF "$m" <<<"$syms"; then echo "LINKED (undefined behaviour risk on chain): $m"; bad=1; else echo "not linked: $m"; fi
done
[ -z "$warned" ] && echo "no frame warnings in $LOG"
[ $bad = 0 ] && echo "sbf-frame-check: OK ($(wc -l <<<"$syms" | tr -d ' ') functions linked)" || exit 1
