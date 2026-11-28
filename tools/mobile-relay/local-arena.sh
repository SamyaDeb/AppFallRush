#!/usr/bin/env bash
# local-arena.sh: the phone's M0 on-chain match on the LOCAL MagicBlock stack, against the Arena's own program id
# (7KUt…gwv4, `--features arena`), never the live one. Nothing here edits shared code: the program, rush-core, maps,
# the shared TS, the keeper and the Arena IDL are exported read-only from the `arena` branch (git archive) into a gitignored
# stage dir. The keeper runs with W3's program switch (FR_PROGRAM=arena, tools/keeper/lib.ts); as a second guard the
# staged copy has the live id replaced by the Arena id, and the script refuses if the live id is still in it.
#
#   bash tools/mobile-relay/local-arena.sh stage           export + pnpm install + config (light)
#   bash scripts/heavy-lock.sh m0-arena-sbf -- bash tools/mobile-relay/local-arena.sh build     cargo build-sbf
#   bash scripts/heavy-lock.sh m0-local-match -- bash tools/mobile-relay/local-arena.sh match   stack + setup + relay
#        + adb reverse + the phone/emulator (Quick Play through the relay) + keeper, then tear the stack down
# Env: REF (default arena) · STAGE (default .mobile-stage) · SERIAL (adb device)
#      LEAD (default 13 = production arenas: set_input_lead, MOBILE-REVIEW N1; LEAD= empty leaves the arena at the program
#      default window 8, the "as is" arm of the N1 A/B) · PARTS (default 3) · INTERVAL_MS (default 50)
#      ARM (Step 2 A/B, MD-19; sets LEAD unless given): asis = LEAD unset + the phone's input fixes off (-fallrushInputAsIs) ·
#      lead13 = LEAD=13 + fixes off · read = LEAD=13 + fixes on (the phone reads input_lead) · read8 = LEAD unset + fixes on.
#      DEVICE_WALLET=1 (A11 G4/G6): the phone's release wallet pick (an installed MWA wallet app, else the device wallet) + the relay
#      gas tank (--fund-from), no dev wallet, no airdrop to the phone.
#      host (A12): like quickplay with DEVICE_WALLET=1, but the lobby host (tools/keeper/host.ts) opens the lobby on demand:
#      an idle phase (IDLE_S, default 45 s) with no phone must open nothing, then the phone's wait opens one match.
#      Every match records chain truth (tools/mobile-relay/world2-recorder.mjs) and runs tools/fullchain/input-health.py on it.
set -uo pipefail
ROOT="${MOBILE_ROOT:-$(cd "$(dirname "$0")/../.." && pwd)}"
PIDS="" # global: the EXIT trap runs after match() returns
REF="${REF:-arena}"
ARM="${ARM:-}"
case "$ARM" in
  asis|read8) LEAD="${LEAD-}" ;;
  lead13|read|'') LEAD="${LEAD-13}" ;;
  *) echo "[local-arena] ARM must be asis|lead13|read|read8" >&2; exit 2 ;;
esac
# M3 (CROWD=1): the keeper's economy on (markets, drop queue, chips: tools/keeper/econ.ts) + the phone's crowd test;
# the keeper runs it in MODE=final only (match-signed)
ECONV=0; [ "${CROWD:-0}" = 1 ] && ECONV=1
ASIS_ARG=""; case "$ARM" in asis|lead13) ASIS_ARG="-fallrushInputAsIs" ;; esac
export FR_PROGRAM=arena
STAGE="${STAGE:-$ROOT/.mobile-stage}"
ARENA_ID=7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4
LIVE_ID=4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4
SDK="${ANDROID_SDK_ROOT:-/Applications/Unity/Hub/Editor/6000.3.28f1/PlaybackEngines/AndroidPlayer/SDK}"
ADB="$SDK/platform-tools/adb"
LOGS="$ROOT/.mobile-logs"; mkdir -p "$LOGS"
MODE="${1:-}"

die() { echo "[local-arena] $*" >&2; exit 1; }
# the local rollup's copy of arena 0: its status byte (Arena offset 1409; 1 LOBBY, 2 RUNNING, 3 DONE)
arena_status() {
  ( cd "$STAGE" && node -e '
    const { PublicKey } = require("@solana/web3.js");
    const a = PublicKey.findProgramAddressSync([Buffer.from("arena"), Buffer.from([0])], new PublicKey(process.argv[1]))[0];
    fetch("http://localhost:7799", { method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getAccountInfo", params: [a.toBase58(), { encoding: "base64", commitment: "processed" }] }) })
      .then((r) => r.json()).then((j) => { const v = j.result && j.result.value; console.log(v ? Buffer.from(v.data[0], "base64")[1409] : "none"); }, () => console.log("err"));
  ' "$ARENA_ID" )
}

# The config guard (MD-09) on the Mac side: nothing this script starts may name the live program or fallrush.fun, except
# exactly https:// or wss://app.fallrush.fun (FIN-07, our host; the same rule as relay.mjs APP_URL_RE).
guard() {
  local f
  for f in "$@"; do
    [ -f "$f" ] || continue
    if grep -q "$LIVE_ID" "$f" || perl -pe 's{(?:https|wss)://app\.fallrush\.fun(?![\w:\@-]|\.\w)}{}gi' "$f" | grep -qi 'fallrush\.fun'; then die "refused: $f names the live program or fallrush.fun"; fi
  done
}

# MOBILE-REVIEW 6025 (28 Nov): the keeper's slice mode (tools/keeper/run.ts, the whole match on chain) used to run
# open_lobby -> request_deal -> start_sim with NO wait for humans, so a phone's join landed after the lobby closed. This
# script patched its staged copy at runtime; since A12 (fin/host) run.ts waits upstream (HUMANS > 0: <= WAIT_HUMANS_S
# before start_sim, like the production daemon's FULL_WAIT_HUMANS_S). stage() refuses a REF without that wait.
SLICE_WAIT_MARK="upstreams local-arena.sh's patch_keeper_slice_wait"
has_slice_wait() { grep -qF "$SLICE_WAIT_MARK" "$1" && grep -q 'if (HUMANS_ENV && HUMANS_ENV > 0) {' "$1"; }

# -fallrushPhoneTarget local: a development build ships the devnet config too and devnet is its default (A11 G4)
QUICKPLAY_ARGS="-fallrushQuickPlay -fallrushPhoneTarget local -fallrushHud -fallrushName A11"

# selftest: $REF's run.ts waits for HUMANS before start_sim in slice mode (no stack, no device)
selftest() {
  local t; t="$(mktemp -d)"
  git -C "$ROOT" show "$REF:tools/keeper/run.ts" > "$t/run.ts" || die "no run.ts on $REF"
  has_slice_wait "$t/run.ts" || die "selftest: $REF run.ts has no slice-mode human wait (A12 upstreamed it)"
  awk '/if \(HUMANS_ENV && HUMANS_ENV > 0\) \{/{w=NR} /sigs.startSim = /{s=NR} END{exit !(w && s && w < s)}' "$t/run.ts" || die "selftest: the wait is not before start_sim"
  rm -rf "$t"; echo "[local-arena] selftest PASS: start_sim waits for HUMANS (<= WAIT_HUMANS_S) in slice mode (upstream run.ts)"
  [ -f "$(git -C "$ROOT" rev-parse --show-toplevel)/tools/keeper/host.ts" ] || die "selftest: no tools/keeper/host.ts"
  echo "[local-arena] selftest PASS: the lobby host is in the tree (mode host)"
  case " $QUICKPLAY_ARGS " in *" -fallrushOnchain "*) die "selftest: quick play also starts the shared auto-play session";; esac
  echo "[local-arena] selftest PASS: quick play starts one session (MobilePlay), not the shared -fallrushOnchain one too"
  case " $QUICKPLAY_ARGS " in *" -fallrushPhoneTarget local "*) ;; *) die "selftest: quick play does not pin the phone to the local stack";; esac
  echo "[local-arena] selftest PASS: quick play pins the phone to the local stack (-fallrushPhoneTarget local)"
}

stage() {
  rm -rf "$STAGE"; mkdir -p "$STAGE"
  git -C "$ROOT" archive "$REF" programs crates maps packages/shared tools/keeper tools/chain-worker docs/arena/interfaces package.json pnpm-lock.yaml pnpm-workspace.yaml \
    | tar -x -C "$STAGE"
  echo "$(git -C "$ROOT" rev-parse "$REF")" > "$STAGE/.ref"
  # second guard: the staged keeper copy cannot name the live program at all (FR_PROGRAM=arena is the first)
  grep -rl "$LIVE_ID" "$STAGE/tools/keeper" "$STAGE/tools/chain-worker" | while read -r f; do sed -i '' "s/$LIVE_ID/$ARENA_ID/g" "$f"; done
  grep -q 'FR_PROGRAM === "arena"' "$STAGE/tools/keeper/lib.ts" || die "keeper has no FR_PROGRAM switch (REF too old?)"
  ! grep -rq "$LIVE_ID" "$STAGE/tools/keeper" "$STAGE/tools/chain-worker" || die "the live id is still in the staged keeper"
  has_slice_wait "$STAGE/tools/keeper/run.ts" || die "the staged keeper ($REF) has no slice-mode human wait: use a REF with A12 (fin/host)"
  mkdir -p "$STAGE/programs/target/idl"
  git -C "$ROOT" show "$REF:docs/arena/interfaces/fall_rush_arena.json" > "$STAGE/programs/target/idl/fall_rush.json"
  grep -q "\"address\": \"$ARENA_ID\"" "$STAGE/programs/target/idl/fall_rush.json" || die "arena IDL address mismatch"
  ( cd "$STAGE" && printf 'packages:\n  - programs\n  - packages/*\n' > pnpm-workspace.yaml && pnpm install --no-frozen-lockfile --silent ) || die "pnpm install failed"
  # relay config: the P2 local config with the Arena program id
  node -e '
    const fs = require("fs");
    const c = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
    c.name = "local stack (Arena program, mobile M0)";
    c._source = "client-unity/Assets/StreamingAssets/chain/local.json with addresses.program = the Arena id (tools/mobile-relay/local-arena.sh)";
    c.addresses.program = process.argv[2];
    fs.writeFileSync(process.argv[3], JSON.stringify(c, null, 2));
  ' "$ROOT/client-unity/Assets/StreamingAssets/chain/local.json" "$ARENA_ID" "$STAGE/relay-local-arena.json"
  guard "$STAGE/relay-local-arena.json" "$STAGE/tools/keeper/lib.ts"
  echo "[local-arena] staged $REF @ $(cut -c1-9 "$STAGE/.ref") in $STAGE"
}

build() {
  [ -d "$STAGE/programs" ] || die "run: local-arena.sh stage"
  cd "$STAGE/programs"
  CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" cargo build-sbf --manifest-path fall_rush/Cargo.toml --features "arena localnet" --sbf-out-dir target/deploy \
    > "$LOGS/arena-sbf.log" 2>&1 || { tail -30 "$LOGS/arena-sbf.log"; die "build-sbf failed"; }
  ls -l target/deploy/fall_rush.so
  shasum -a 256 target/deploy/fall_rush.so | tee "$LOGS/arena-sbf.sha256"
}

match() {
  [ -f "$STAGE/programs/target/deploy/fall_rush.so" ] || die "run: local-arena.sh build"
  guard "$STAGE/relay-local-arena.json"
  local STACK_RE="mb-stack|mb-test-validator|solana-test-validator|ephemeral-validator|query-filtering-service|vrf-oracle"
  # a heavy-lock.sh wrapper WAITING for the lock carries its job's script (validator names) in its command line: not a validator
  local RUNNING; RUNNING="$(pgrep -fl "$STACK_RE" | grep -v 'heavy-lock\.sh' || true)"
  [ -n "$RUNNING" ] && die "a validator is already running: $(echo "$RUNNING" | head -3)"
  PIDS=""
  # only this script's own processes and their descendants (never pkill by name: other sessions run validators too)
  tree() { local p c; for p in "$@"; do echo "$p"; for c in $(pgrep -P "$p" 2>/dev/null); do tree "$c"; done; done; }
  cleanup() {
    trap - EXIT INT TERM
    local all; all="$(tree $PIDS | sort -u | tr '\n' ' ')"
    for p in $all; do kill -TERM "$p" 2>/dev/null; done; sleep 3; for p in $all; do kill -9 "$p" 2>/dev/null; done
    "$ADB" ${SERIAL:+-s "$SERIAL"} reverse --remove tcp:8788 2>/dev/null
    "$ADB" ${SERIAL:+-s "$SERIAL"} reverse --remove tcp:8899 2>/dev/null
    "$ADB" ${SERIAL:+-s "$SERIAL"} reverse --remove tcp:7799 2>/dev/null
    "$ADB" ${SERIAL:+-s "$SERIAL"} reverse --remove tcp:7800 2>/dev/null
    rm -rf "$STAGE/programs/test-ledger" "$STAGE/programs/magicblock-test-storage" # ~3 GB of throwaway chain data per run
    echo "[local-arena] stack stopped"
  }
  trap cleanup EXIT INT TERM
  local P="$STAGE/programs"; cd "$P"; rm -rf ./magicblock-test-storage ./test-ledger
  local WALLET; WALLET=$(solana-keygen pubkey "$HOME/.config/solana/id.json")
  RUST_LOG=info mb-stack --reset \
    --account mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev "$P/tests/fixtures/local-validator-identity-account.json" \
    --upgradeable-program "$ARENA_ID" "$P/target/deploy/fall_rush.so" "$WALLET" \
    --url https://api.devnet.solana.com --clone-upgradeable-program KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5 \
    > "$LOGS/mb-stack.log" 2>&1 < /dev/null &
  PIDS="$!"
  for i in $(seq 1 240); do grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" && { echo "[local-arena] stack ready after ${i}s"; break; }; sleep 1; done
  grep -q "MagicBlock stack is ready" "$LOGS/mb-stack.log" || { tail -30 "$LOGS/mb-stack.log"; die "mb-stack not ready"; }
  VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:8899 WEBSOCKET_URL=ws://localhost:8900 RUST_LOG=info vrf-oracle > "$LOGS/vrf-base.log" 2>&1 < /dev/null &
  PIDS="$PIDS $!"
  VRF_ORACLE_SKIP_PREFLIGHT=true RPC_URL=http://localhost:7799 WEBSOCKET_URL=ws://localhost:7800 RUST_LOG=info vrf-oracle > "$LOGS/vrf-er.log" 2>&1 < /dev/null &
  PIDS="$PIDS $!"
  sleep 3
  solana airdrop 100 "$WALLET" --url http://localhost:8899 >/dev/null 2>&1 || true
  solana program show "$ARENA_ID" --url http://localhost:8899 | head -4

  cd "$STAGE"
  export P2_NET=local
  # setup.ts is idempotent; the keeper's waitSig returns at "processed" while the base connection preflights at
  # "confirmed", so init_arena can miss the config it just created (3012 AccountNotInitialized): retry, bounded
  local try_
  for try_ in 1 2 3; do
    ECON=$ECONV ARENA=0 PARTS=${PARTS:-3} node_modules/.bin/tsx tools/keeper/setup.ts > "$LOGS/setup.log" 2>&1 && break
    # 3012 (config), 3007 (init_input before the new arena account is visible: still System-owned) and 6021 BadMap at
    # seal_map (the last chunk not yet visible): the same race; the upload resumes
    grep -qE "AccountNotInitialized|AccountOwnedByWrongProgram|BadMap" "$LOGS/setup.log" && [ "$try_" -lt 3 ] || { tail -20 "$LOGS/setup.log"; die "setup failed"; }
    echo "[local-arena] setup: a fresh write not yet visible at confirmed (try $try_), retrying"; sleep 3
  done
  echo "[local-arena] setup ok: $(tail -1 "$LOGS/setup.log" | cut -c1-200)"

  # the A/B arms need the phone's own signing transport (M0's -fallrushRelayKeys path has none of the phone rules)
  [ -n "$ARM" ] && [ "${SIGNED:-0}" != 1 ] && die "ARM needs SIGNED=1 (match-signed or quickplay)"
  local RUN="m$([ "${SIGNED:-0}" = 1 ] && echo 1-signed || echo 0)-local-${ARM:+$ARM-}$(date +%Y%m%d-%H%M%S)"
  # chain truth for the A/B: every World account of the Arena program on the local rollup, raw (world2.bin)
  ( cd "$ROOT" && exec node tools/mobile-relay/world2-recorder.mjs --ws ws://localhost:7800 --program "$ARENA_ID" \
      --http http://localhost:7799 --out "$LOGS/$RUN-world2" ) > "$LOGS/$RUN-world2.log" 2>&1 &
  PIDS="$PIDS $!"
  # A11 G4 (DEVICE_WALLET=1): the phone uses the release wallet pick (-fallrushReleaseWallet) and the relay's gas tank
  # funds it from the local stack's payer (--fund-from, the release path), instead of the dev wallet + --airdrop-local
  local GAS_ARGS="--airdrop-local"
  [ "${DEVICE_WALLET:-0}" = 1 ] && GAS_ARGS="--fund-from $HOME/.config/solana/id.json"
  if [ "${SIGNED:-0}" = 1 ]; then
    # M1 (MD-04): the key-less relay; the phone signs everything (its dev wallet is airdropped on the local stack)
    ( cd "$ROOT" && exec node --experimental-strip-types --no-warnings tools/mobile-relay/relay.mjs \
        --config "$STAGE/relay-local-arena.json" $GAS_ARGS ) > "$LOGS/$RUN-relay.log" 2>&1 &
  else
    # M0: the P3 relay holds dev keys on the local stack
    ( cd "$ROOT" && exec node tools/p3/chain-relay.mjs --net local --config "$STAGE/relay-local-arena.json" \
        --keys "$STAGE/.relay-keys-local.json" --fund-from "$HOME/.config/solana/id.json" --fund-lamports 1000000000 ) \
      > "$LOGS/$RUN-relay.log" 2>&1 &
  fi
  PIDS="$PIDS $!"
  sleep 3
  local A=("$ADB"); [ -n "${SERIAL:-}" ] && A+=(-s "$SERIAL")
  "${A[@]}" reverse tcp:8788 tcp:8788 || die "adb reverse failed (no device?)"
  # MD-04: the phone asks the base RPC for its own create_session blockhash (never the relay's)
  [ "${SIGNED:-0}" = 1 ] && { "${A[@]}" reverse tcp:8899 tcp:8899 || die "adb reverse 8899 failed"; }
  # the phone's own rollup RPC (B1 gate_mode, N1 input_lead, S6 cross-check, A1 blockhash): without it the gate read
  # fails closed and the phone refuses to join
  [ "${SIGNED:-0}" = 1 ] && { "${A[@]}" reverse tcp:7799 tcp:7799 && "${A[@]}" reverse tcp:7800 tcp:7800 || die "adb reverse 7799/7800 failed"; }
  "${A[@]}" shell am force-stop com.fallrusharena.app
  if [ "${HOST:-0}" = 1 ]; then
    # A12 lobby host (tools/keeper/host.ts): it opens a lobby only when the relay reports a waiting phone. First an idle
    # phase with NO phone: no lobby, no transaction, the arena and the authority balance unchanged.
    ( cd "$STAGE" && exec env HOST_ENABLE=1 P2_NET=local FR_PROGRAM=arena ARENA=0 RELAY_STATUS_URL=http://127.0.0.1:8788/status \
        HOST_STATE_DIR="$LOGS/$RUN-host" HOST_POLL_MS=1000 HOST_DAILY_CAP="${HOST_DAILY_CAP:-2}" HOST_EXIT_AFTER=1 \
        HOST_WAIT_HUMANS_S="${WAIT_HUMANS_S:-30}" HOST_MATCH_TIMEOUT_S=3600 HOST_STATUS_PORT=8792 ${LEAD:+LEAD=$LEAD} \
        INTERVAL_MS="${INTERVAL_MS:-50}" node --experimental-strip-types --no-warnings tools/keeper/host.ts ) > "$LOGS/$RUN-host.log" 2>&1 &
    HOST_PID=$!; PIDS="$PIDS $HOST_PID"
    local s0 b0 s1 b1
    sleep 5; s0="$(arena_status)"; b0="$(solana balance "$WALLET" --url http://localhost:8899 --lamports | cut -d' ' -f1)"
    echo "[local-arena] host idle phase: ${IDLE_S:-45} s with no phone (arena status $s0, authority $b0 lamports)"
    sleep "${IDLE_S:-45}"
    s1="$(arena_status)"; b1="$(solana balance "$WALLET" --url http://localhost:8899 --lamports | cut -d' ' -f1)"
    echo "[local-arena] host idle phase done: arena status $s1, authority $b1 lamports, relay $(curl -s http://127.0.0.1:8788/status | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const j=JSON.parse(s);console.log("clients "+j.clients+" waitingLobby "+j.waitingLobby)})'), host $(curl -s http://127.0.0.1:8792/status)"
    grep -q " OPEN " "$LOGS/$RUN-host.log" && die "host idle phase: a lobby was opened with no phone waiting"
    [ "$s0" = "$s1" ] && [ "$b0" = "$b1" ] || die "host idle phase: the arena or the balance changed with no phone waiting"
    echo "[local-arena] host idle phase PASS: no lobby opened, arena and balance unchanged"
  fi
  "${A[@]}" logcat -c
  local UARGS="-fallrushOnchain local -fallrushOnchainAuto 600 -fallrushHud -fallrushName A11 $([ "${SIGNED:-0}" = 1 ] || echo -fallrushRelayKeys)"
  # M1 Quick Play: the menu's PLAY path (MobilePlay: whole 4-round match), the keeper runs the whole match (slice)
  # no -fallrushOnchain here: it starts the shared auto-play session as well (not a whole-match Quick Play); the
  # phone's own default target in a development build is local, pinned by its shipped config
  [ "${QUICKPLAY:-0}" = 1 ] && UARGS="$QUICKPLAY_ARGS"
  [ "${HOST:-0}" = 1 ] && UARGS="$UARGS -fallrushName A12host"
  UARGS="$UARGS $ASIS_ARG"
  [ "${CROWD:-0}" = 1 ] && UARGS="$UARGS -fallrushCrowdTest" # M3: the phone bets and buys a drop (MobileCrowdTest)
  [ "${DEVICE_WALLET:-0}" = 1 ] && UARGS="$UARGS -fallrushReleaseWallet" # A11 G6: the release pick (wallet app if installed, else device)
  echo "[local-arena] arm ${ARM:-none}: keeper LEAD=${LEAD:-unset} phone ${ASIS_ARG:-input fixes on}"
  "${A[@]}" get-serialno | grep -q '^emulator-' && UARGS="-force-gles $UARGS"   # MD-11
  "${A[@]}" shell "am start -n com.fallrusharena.app/com.fallrusharena.mobile.FallRushActivity -e unity '$UARGS'" >/dev/null
  ( "${A[@]}" logcat -s Unity:I > "$LOGS/$RUN-phone.log" 2>&1 ) &
  PIDS="$PIDS $!"
  for _ in $(seq 1 120); do grep -q 'waitingLobby\|lobby' "$LOGS/$RUN-relay.log" 2>/dev/null && break; sleep 1; done
  echo "[local-arena] keeper LEAD=${LEAD:-unset (program window 8)} PARTS=${PARTS:-3} INTERVAL_MS=${INTERVAL_MS:-50}"
  # a phone-signed run holds the lobby for one human seat, like production (daemon FULL_WAIT_HUMANS_S = 20 s)
  [ "${SIGNED:-0}" = 1 ] && { has_slice_wait "$STAGE/tools/keeper/run.ts" || die "the staged keeper has no slice-mode human wait"; }
  if [ "${HOST:-0}" = 1 ]; then
    wait "$HOST_PID"; echo "[local-arena] host exit $? (one match on demand, HOST_EXIT_AFTER=1)"
    grep -E '\[host\]' "$LOGS/$RUN-host.log" | grep -vE '  run ' | cut -c1-300
    grep -E '  run (== match|  humans|  tick|\{"realTime|run host)' "$LOGS/$RUN-host.log" | cut -c1-200 | tail -14
    echo "[local-arena] arena status after the hosted match: $(arena_status) (3 = DONE)"
    cp "$LOGS/$RUN-host.log" "$LOGS/$RUN-keeper.log"
  else
  env ${LEAD:+LEAD=$LEAD} $([ "${SIGNED:-0}" = 1 ] && echo "HUMANS=1 WAIT_HUMANS_S=${WAIT_HUMANS_S:-20}") ECON=$ECONV ARENA=0 MATCHES=1 MODE=${KEEPER_MODE:-final} INTERVAL_MS=${INTERVAL_MS:-50} RUN=$RUN \
    node --experimental-strip-types --no-warnings tools/keeper/run.ts > "$LOGS/$RUN-keeper.log" 2>&1
  echo "[local-arena] keeper exit $?"
  fi
  sleep 8
  "${A[@]}" exec-out screencap -p > "$LOGS/$RUN-phone.png" 2>/dev/null || true
  tail -2 "$LOGS/$RUN-keeper.log" | cut -c1-300
  grep -E '\[relay\] tick|\[mrelay\]' "$LOGS/$RUN-relay.log" | tail -8 | cut -c1-200
  grep -E '\[onchain\] (tick|RESULT|joined|session)|\[mobile-tx\]' "$LOGS/$RUN-phone.log" | tail -12 | cut -c1-260
  # one file per World account and match serial; only existing local files reach input-health.py (never its URL default)
  for f in "$LOGS/$RUN-world2"/*.world2.bin; do
    [ -f "$f" ] || { echo "[local-arena] no world2 recorded (see $LOGS/$RUN-world2.log)"; break; }
    local H="$LOGS/$RUN-input-health-$(basename "$f" .world2.bin).txt"
    python3 "$ROOT/tools/fullchain/input-health.py" "$f" > "$H" 2>&1
    echo "[local-arena] input health (chain truth, $(basename "$f")):"; cut -c1-200 "$H"
  done
  grep -E '\[onchain\] (inputs applied|phone input)' "$LOGS/$RUN-phone.log" | tail -4 | cut -c1-300
  grep -E '\[mcrowd\]' "$LOGS/$RUN-phone.log" | tail -8 | cut -c1-240
  echo "[local-arena] logs: $LOGS/$RUN-*"
}

case "$MODE" in
  stage) stage ;;
  selftest) selftest ;;
  build) build ;;
  match) match ;;
  match-signed) SIGNED=1 match ;;
  quickplay) SIGNED=1 QUICKPLAY=1 KEEPER_MODE=slice match ;;
  host) SIGNED=1 QUICKPLAY=1 KEEPER_MODE=slice HOST=1 DEVICE_WALLET=1 match ;;
  *) die "usage: local-arena.sh stage|selftest|build|match|match-signed|quickplay|host" ;;
esac
