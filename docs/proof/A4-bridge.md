# A4: the W4 chain bridge (`tools/arena-bridge`), critical path item 3

Branch `cp/d-bridge` (from `arena` `54ea903`). Status 2026-11-27 (evening): bridge-api **v1.2** (cp/c-gateway `442c147`) implemented, program **v1.2-P**
(cp/b-program) transaction shapes, the independent review's findings fixed (§6.1), tested over a chain emulator. **Not yet run against the local MagicBlock stack** (that is R5).
Nothing deployed, no devnet. Rulings applied: CP-03 (seat keys), CP-04 (hybrid batching), CP-05 (pool, lock, polling,
stuck verdict) from `CP-DECISIONS.md` (arena-cp), plus the lead's red-team requirements.

## 1. Layout

`node tools/arena-bridge/src/main.ts` (Node 24 strips the types; no tsx, no build). Dependencies from the pnpm store
(`pnpm install --ignore-workspace --prefer-offline` in `tools/arena-bridge`: `@solana/web3.js` 1.99.0, `bs58`; 54
packages hard-linked, no new disk). The keeper is not imported (its `lib.ts` loads a wallet at import time); the
pieces taken from it are copied with attribution in the file headers.

| File | Role |
|---|---|
| `src/server.ts` | HTTP (bridge-api v1.2 §1–§3): auth (constant-time), idempotency (a stored 200 is returned for the same key **and body**; running → joined; refusals never stored), create held 25 s then 503, the `abort` job |
| `src/bridge.ts` | per match: create (resumable steps), commit / reveal (batched), advance, crank to the gate (ladder, stuck verdict), settle, abort, resume from chain, `/world` `/deadline` `/gate`, the arena pool |
| `src/wal.ts` | write-ahead job log + event outbox (fsync per record, torn tail terminated, compaction at start), one-process lock (`mkdir` lock dir + pid), in-flight de-duplication |
| `src/seats.ts` | HKDF seat keys and the create key → Match id derivation (the one module the custody decision touches) |
| `src/sender.ts` | lanes (crank: fire-and-forget; decide: confirmed, preflight), blockhash by slot age, write-ahead signature, resend / re-sign, failover |
| `src/batch.ts` | per-phase coalescing (5 commits / 12 reveals or 30 ms), pre-batch re-read, failed batch → blamed index + singles in parallel |
| `src/ladder.ts` | 6000 → 4500 → 2250 → 1000, the stuck verdict |
| `src/poller.ts` | one `getMultipleAccounts` per arena per 150 ms, one in flight (Arena, WorldAcc, Match, DropQueue, 12 InputBufs, same slot) |
| `src/rpc.ts` | JSON-RPC with deadlines; 429 / 5xx / timeouts = transient, backoff |
| `src/ix.ts`, `src/layout.ts`, `src/errors.ts` | raw instructions (`version` 1.1 / 1.2 = v1.2-P; `w3c` = the cp/e-settle `join_agent`), account layouts (v1.2 `over`), 60xx / 61xx names; every builder checked against the IDLs (`test/idl.test.ts`) |
| `src/events.ts` | durable, ordered push to `/internal/v1/chain-events`; 422 = dropped with a log line |
| `src/emulator/` | the chain emulator (§6) and the fixture loader |
| `src/app.ts`, `src/main.ts` | wiring; `--emulator`; env from `~/.config/fall-rush/arena-bridge/.env` (0600) |

## 2. Seat keys and custody (CP-03)

```
seed = HKDF-SHA256(ikm  = master (32 CSPRNG bytes, ARENA_SEAT_MASTER in its own 0600 file
                          ~/.config/fall-rush/arena-bridge/seat-master.env; the bridge refuses to start otherwise),
                   salt = "fallrush-arena-seat-v1",
                   info = "fallrush-arena-seat-v1" ‖ genesis hash (32, getGenesisHash) ‖ program id (32) ‖ arena (32)
                          ‖ Match PDA (32) ‖ slot u8,
                   L    = 32)  → ed25519 (Keypair.fromSeed)
match_id = HMAC-SHA256(master, "fallrush-arena-match-id-v1" ‖ genesis ‖ create Idempotency-Key)[..16]
```
Vector (`test/units.test.ts`, master `01..20`, genesis `07`×32, arena `01`×32, match `02`×32): slot 0
`2ATqAe6cr63xRSoFYW8CWp3DSrvj2e8XhvxSDw38wobv`, slot 11 `B2Ysc6qmvNX9tLd9pKCFqeMktPjhvBxGF69qbS2fBpLX`.
- The master is never derived from the authority or a fee payer (start refuses a master equal to a signing seed); it is
  never logged or serialized (`toJSON` redacts; the logger redacts key-like fields).
- Seats hold no SOL (the decision lane's payer pays) and get **no session token** (`join_agent` passes the program id
  for the optional account). v1.1 / v1.2-P `join_agent(slot, wallet)`: the seat key is passed as `wallet`; the W3c
  build (`w3c`, not deployed) passes the create's `seats[].claim_key` and `callsign`.
- Start refuses one key for authority, crank payer and decision payer (unless `ARENA_BRIDGE_DEV=1`).
- The match id from the create key: a create resumed after a crash lands on the same Match PDA, never a second match.

**Custody statement:** custodial seats; the operator signs on the agent's behalf. A commitment proves the intent was
fixed before the beat's reveals and before the beat ran, not that the agent chose it. Whoever holds the master can sign
for any seat of a match until it ends; whoever holds the bridge token can ask the bridge to commit for a seat.
A seat whose ring already holds another commitment for the beat gets **409 `CommitMismatch`** with `existing` (the
ring's commitment, hex) and an `ALERT_commit_mismatch` log line, never a success; the gateway aborts (P0).

## 3. Idempotency, the job log, resume

- Records (`$ARENA_BRIDGE_DATA/jobs.wal.jsonl`, default `~/.local/state/fall-rush/arena-bridge`, never in the repo):
  `begin`, `sig` (**written before the transaction is sent**, one per signature of a job), `done` (the 200 + a hash of
  the request body), `drop` (a refusal: not stored), `match` (create key → arena / match id / masks / state), `ev` /
  `evack` (outbox). A torn last line is ignored and terminated before the next append. Finished matches' keys are
  compacted away at start. Lock: an atomic `mkdir` of `bridge.lock/` with the pid inside (a dead pid's lock is taken
  over); Node has no `flock(2)`.
- Stored responses are tied to the body (v1.2 §3 rule 2): the same key with another commitment is evaluated again →
  `CommitMismatch`. In-flight join is per key + body.
- Lost response / crash recovery: commit → the ring record equals the request → 200 with the **signature that landed**
  (every WAL signature of the key is checked with `getSignatureStatuses`; not simply the newest); reveal → ring
  `state 2` with the same values → 200; advance → `Arena.beat > beat` and one of its WAL signatures landed → 200. A
  status RPC that fails is 503 (retry), never a refusal.
- Create: held 25 s, then 503; the retry joins the running create. Every step is checked on chain first. A create that
  failed and was not completed by a retry within `createTtlMs` (5 min), and a VRF timeout (90 s), run the abort
  procedure (§4) and finalize, so the arena does not leak.
- Resume at start: every match of the log that is not final (`settled` / `aborted` are written only once the Match is
  back on Solana) is rebuilt from the chain and continued: create, crank to the gate, finish (end_sim, markets,
  finalize), or the abort procedure.

## 4. Sending, batching, cranking, the stuck verdict, the end

- **Two lanes in one process** (CP-05): crank (fire-and-forget) and decision (confirmed, preflight); a lane with 5
  transport failures in a row hands its traffic to the other. Batched instructions are built with the payer of the lane
  that sends them (review M4).
- **Blockhash:** refreshed when 60 slots behind the slot clock or after 64 signatures with it; a job is re-signed
  **only** when its blockhash is dead (140 slots), never on a timer; before a preflight refusal is trusted, the job's
  earlier signatures get 2 s to show a late status (review H1: an advance that landed as A and was re-signed as B
  returns A).
- **Batching (CP-04 / v1.2 §2.2):** per (match, beat, phase): flush at 5 commits / 12 reveals or 30 ms; a fresh poll
  before building answers satisfied jobs; a failed batch's instruction index maps to its job, every other instruction
  goes alone in parallel. Advance alone. `slot ≥ 12` → `SlotOut`, `now ≥ deadline` → `CommitClosed` locally; a job is
  only refused from a fresh poll. Reveals wait only while commits of the beat are in flight (≤ 1.5 s).
- **Crank loop:** a crank every 12 ms, all 22 accounts (arena / world / event log / match writable, DropQueue at 21);
  unique signatures from `budget − (nonce % 64)` (B: budget variation never changes the World) and the 64-signature
  blockhash refresh: **52 distinct cranks/s, 0 byte-identical duplicates** over the emulator (`test/review.test.ts`
  H4; one match needs ≈ 34/s). A watchdog-advanced later beat is cranked too.
- **Ladder and verdict:** a landed `ComputationalBudgetExceeded` at the current rung → one rung down, resend; World
  progress → 6000. **Stuck** only when, at one `tick:part`, every rung down to 1000 landed out of compute (1000 twice;
  a signature counts once). RPC errors, timeouts, 429s, dead blockhashes, cranks that never land: never evidence.
- **Abort procedure** (stuck verdict, `abort` job, VRF timeout, lobby TTL; v1.2 §5): **one transaction**
  `[abort_match, crank, abort_arena]` (the crank sees the Match Aborted while the arena still runs, so v1.2 P6 sets
  `over = 2`: the program sets it only for a RUNNING arena), retried with backoff until it lands; decision jobs are
  refused (`MatchOver`) from the moment the abort starts; `Aborted` pushed once; then the finish.
- **Finish:** end_sim (DONE); if the Match has markets (`MATCH_ECON`), **no finalize** before the markets settle
  (Track F; state `markets_pending`, resumed); else `finalize_match` and wait until the Match is back on Solana; only
  then `settled` / `aborted` and `Settled`. Every step retried.

## 5. Events

`GatedStart` (seed = `Match.vrf_seed`), `IntentCommitted` / `IntentRevealed` (tx), `BeatAdvanced` (+ `deadline_slot`),
`GateReached` (from the polled account, + `deadline_slot`), `Settled {champion, tx = finalize, status}` (after the
Match is back on Solana), `Aborted {reason, tx, beat, tick?, part?}`: pushed once, for the bridge's own abort and when
a poll shows the match aborted by anyone (Match Aborted, `over == 2`, the arena ABORTED). 422 = dropped with a log line.

## 6. Results

**Bridge tests** (`cd tools/arena-bridge && pnpm test`, 2026-11-27): see `docs/proof/a4/bridge-tests.txt`
(units, IDL, WAL, sender, batch, bridge over the emulator, review regressions, v1.2).

### 6.1 The independent review (C1, H1–H4, M1–M5, low)

Every finding got a test that failed on `7a4e9cf` before the fix and passes after: `docs/proof/a4/review-tests.txt`
(C1 concurrent leases, H1 re-signed advance, M5 status RPC failure, H2 one-transaction abort + refused decisions,
H2 markets before finalize, H3 v1.2-P `join_agent` + the IDL check against cp/b-program's IDL, H4 crank throughput,
M1 create TTL / VRF timeout / finalize retry, M3 torn WAL tail, M4 payer at send time, low: u32 → 400, one-key refusal).
The two vacuous tests were fixed: the RPC-outage test has a heavy tick (CU-outs happen during the outage), and "arena
released" is read from chain state (Match Aborted / Completed and back on Solana, a new create leases the arena).

### 6.2 Contract suite (bridge-api v1.2, cp/c-gateway `442c147`)

`bash tools/arena-bridge/scripts/contract.sh` (bridge over the emulator, `ARENA_PROGRAM_VERSION=1.2`, events pushed to
the test gateway via `ARENA_BRIDGE_CONTRACT_GATEWAY` / `ARENA_GATEWAY_URL`, `--test-threads=1`), built in the detached
worktree `~/Downloads/cp-d-gwtest` under the heavy lock: **10 passed, 2 failed** (`docs/proof/a4/contract-442c147.txt`).

| Test | Result |
|---|---|
| `a_wrong_token_fails_loudly` | ok |
| `contract_program_rules_and_error_mapping` (start World + beat-0 gate byte-equal to the preview of the reported seed) | ok |
| `contract_v1_2_concurrent_seat_jobs_and_commit_mismatch` | ok |
| `contract_v1_2_world_fields_final_alive_and_abort` | ok |
| `retries_after_a_lost_response_are_idempotent` (fault proxy) | ok |
| `beats_over_http_with_a_lost_advance_response_stay_verified` | **FAILED: P0 at beat 0** (needs a simulating chain) |
| `full_match_through_the_http_bridge_with_pushed_events` | **FAILED: P0 at beat 0** (needs a simulating chain) |
| `error_mapping_round_trip`, `rpc_layout_round_trip`, `no_account_subscription_in_the_gateway`, `the_world_is_polled_every_150_ms`, `full_match_verified_from_the_rollup_rpc` | ok (no bridge / the reference bridge) |

**Why the two fail, and the decision:** the emulator does not simulate; its gates replay the Worlds of one real match
(W3 R4, its seed and its intents). That is enough for the start World and the first (non-RUSH) gate of a match created
without a seed, which is why the rules test passes, but these two tests force their own seed and drive 40 beats with
their own intents. Stepping the World the way the program does needs exports the WASM build does not have:
`crates/rush-core-wasm` exposes `rc_init` / `rc_step_chain` / `rc_set_intents` / `rc_set_league` / `rc_beat_max`, but
not `director::start_match(vrf_seed, 12, roster_hash)` from the gated set-up, `BeatMark::at` / `beat_boundary`, or the
gated `load_round` path, and adding them means changing a core crate (track A's) and a wasm32 build. **Too big for this
run: those two tests run on the local MagicBlock stack in R5** (the real program steps rush-core).

**Throughput over the emulator** (12 agents, real fsync): a v1.1 gateway sending seat jobs one at a time ~4.1 s per
beat; concurrent seat jobs (v1.2) 0.8–1.1 s per beat, batches 5, 5, 2 commits + 12 reveals.

**The emulator** (`src/emulator/chain.ts`): the gated program's rules over the real account layouts behind JSON-RPC;
decodes the bridge's real transactions (signatures verified, 1,232 B limit, blockhash expiry, preflight vs landed
failures, duplicates); argument sizes and account counts as the built IDL (stricter than Anchor), the W3c callsign
rule, the program's crank order (arena not RUNNING → nothing written; then an Aborted Match → `over = 2`). Faults:
429s, timeouts, failing RPC methods, lost sends, status lag, failing instructions, heavy ticks, stalls, slow VRF.
It is not the program: R5 on the local stack is the real check.

## 7. Design, not built yet

**Arena pool (CP-05).** Built: static pool `ARENA_IDS` (2 local; the emulator runs 8 for the contract suite), a lease
reserved synchronously and verified from chain (free = not RUNNING and its last Match Completed / Aborted and back on
Solana), released only at the final state, `Busy` 503 when full, create TTL. Not built: the check that every pool
arena has its DropQueue + 5 Markets, setup of the second local arena (`tools/keeper/setup.ts FROM_ARENA=5`).

**Fee-vault commits and top-up.** Long-lived delegated accounts (5 Markets, the DropQueue) commit only through
`econ COMMIT_ECON` with `a = 1` (`magic::commit_with_fee_vault`, paid by the DropQueue PDA), after settle, once per
match; the bridge will run `tools/keeper/topup.ts` `lamportsDelegatedTransferIx` before the DropQueue's balance falls
under N × 1,000,000 lamports. Commits per gated match: Match `finalize_match` = 1 (the bridge sends no `commit_round`;
§10 allows ≤ 4); Markets + DropQueue: 1 fee-vault commit each after settle (Track F); ArenaVault, Arena, WorldAcc,
EventLog, InputBufs: 0. Each lifecycle signature is in the WAL (`life:<m>:<what>`).

## 8. Open

- **Track F:** `settleMarkets` is a stub that never settles: a Match with markets stays `markets_pending` (not
  finalized, the arena not free) until it exists.
- **W3c (cp/e-settle):** the `w3c` switch builds `join_agent(slot, wallet, callsign)` + the Match account from
  `create.seats`; untested against a built W3c program.
- **R5 on the local stack:** the real create path (create / delegate / open_lobby / VRF / joins / start), the two
  preview tests, 3 full matches, kills mid-beat and between advance and gate, 2 matches in parallel — none of this has
  run against the real program yet.
- **For B:** the `[abort_match, crank, abort_arena]` abort transaction relies on the crank setting `over = 2` for a
  RUNNING arena whose Match is Aborted (gate.rs `tick_inner_gated`); please confirm, or let `abort_arena` set `over`.
- **For C:** `abort` answers after the abort transaction landed and a poll shows it; the finish (finalize) runs after.

## 9. R5: the local end-to-end harness (critical path item 6)

**Status: harness built and dry-run; R5 has NOT passed** (the program fixes are not merged; the dry runs used a scratch
build and are harness tests, not evidence). Branch `cp/r5` from `arena-cp` `198ccd8`.

### 9.1 One command

```bash
# the Arena .so must be the --features arena,localnet build (local VRF test queue), e.g. from the merged tree:
#   cd programs && CARGO_BUILD_JOBS=2 cargo build-sbf --manifest-path fall_rush/Cargo.toml --features arena,localnet --sbf-out-dir target/arena-local
bash scripts/a4-r5.sh programs/target/arena-local/fall_rush.so --matches 3                      # 3 full League matches
bash scripts/a4-r5.sh <so> --matches 2 --parallel 2                                             # 2 at once on arenas 5 and 6
bash scripts/a4-r5.sh <so> --matches 1 --kill mid-beat        # SIGKILL the bridge inside a decision beat, restart
bash scripts/a4-r5.sh <so> --matches 1 --kill advance-gate    # SIGKILL right after an advance lands, before its gate
#   other options: --rounds full|final_only  --seed N  --econ harness|none  --pace 1|0  --label name  --dry-run
```
What it does, all under `scripts/heavy-lock.sh` (released at the end, the stack always torn down):
1. refuses a dirty tree (unless `--dry-run`, written as `dryrun-*`); builds the gateway from this tree
   (`R5_GW_PROFILE`, default `release`; `test` = opt-level 2 in `target/debug`, used by the dry runs);
2. the local MagicBlock stack as `scripts/w3-local.sh` (mb-stack + 2 VRF oracles) with the given `.so` at
   `7KUt…gwv4`; session-keys, **mpl-core and the MagicBlock committor program** cloned read-only from devnet (nothing is
   sent to devnet);
3. `tools/arena-bridge/r5/setup.ts` (raw instructions, no Anchor): config, the 5 sealed map blobs, **2 pool arenas (5, 6)**
   each with 12 InputBufs (the build's `init_input`), `set_arena` (PARTS 1, slot 50 ms), delegation of arena / world /
   event log / inputs, the **DropQueue + 5 Markets** (created + delegated), `set_input_lead 13` on the rollup, the
   treasury, the drop buyer's ChipBalance (init + delegate + faucet), SOL for the bridge's crank payer;
4. `tools/arena-bridge/r5/driver.ts`: starts the bridge (`ARENA_IDS=5,6`, v1.2) and the gateway (`ARENA_CHAIN=bridge`,
   `ARENA_ER_RPC_URL` = the local rollup, `ARENA_SEAT_FILL=house`), creates the worlds through
   `POST /internal/v1/worlds`, and plays every house seat: at each `beat_open` it reads the seat's StateView and acts
   (~20 % AUTO, else a legal non-AUTO intent of the round's mode with a legal argument; deterministic per seed, match,
   beat, seat; a refused intent → `auto`);
5. per match it writes `m<i>.json`, `m<i>-replay.json`, `m<i>-gates.bin.gz` (`R5GV1`: every gate's chain World) and the
   logs (`bridge.log`, `gateway.log`, `driver.log`), then `summary.json`, `run.json` (commit, `.so` sha256, gateway
   binary sha256, args, stack log sha256) and `SHA256SUMS` in `docs/proof/a4/r5/<UTC>-<name>-<commit>/`; every secret
   value is searched for in the outputs before they are written ("secrets scan").

Keys: `~/.config/fall-rush/arena-r5/` (0600, generated when missing: gateway salt / service / token secrets, the
bridge token, the seat master, the crank payer); state (WAL, gateway state, map and buyer keys):
`~/.local/state/fall-rush/arena-r5/`. Neither is in the repo; values are never printed.

### 9.2 What "gateway display = chain" means here

The driver reads the Arena + WorldAcc from the rollup itself every 25 ms and records the World at every gate
(`gate_reached ∧ part_pending = 0`, keyed `Arena.beat − 1`), hashing it with `World::hash` (FNV-1a 64 over the canonical
bytes, `rush_core::vectors::Fnv`). A beat is **equal** when that hash = the gateway's `/replay` record of the beat (the
preview's hash) **and** = the `verify` frame the gateway pushed to spectators (`ok: true`). **P0** = any hash mismatch,
any `verify` frame not ok, any `reload` frame, any gateway `P0_*` / `p0_suspect` alert. Also recorded: beats the driver
missed on chain (`missingChain`), beats the gateway left unverified, gate tick vs `start_tick + ticks`.

### 9.3 Kills, parallel, econ (how the harness does them)

- `--kill mid-beat`: at a seeded decision beat in [3, 12], 50–600 ms after the seats acted (commits / reveals in
  flight), SIGKILL the bridge, restart it 1.5 s later; recorded: the chain's commit / reveal masks at the kill, the
  restart, the bridge's `resume` line, and the match must still finish with every gate equal.
- `--kill advance-gate`: as soon as the driver sees an advance on chain (`Arena.beat` moved, gate not reached), SIGKILL,
  restart; `gateAfterKill` says whether the gate was already reached by then (the kill came too late).
- `--parallel 2`: two matches at once; the bridge's pool leases arenas 5 and 6.
- `--econ harness` (default): the bridge opens no markets, so the driver sends `open_markets` (it also binds the
  DropQueue to the match: without it no Chaos Drop can be bought), places a 10 RUSH Champion bet, buys one Chaos Drop
  (wind gust) in the Final's RUSH. That sets `MATCH_ECON`, and the bridge's Track F stub then stops in
  `markets_pending`; the driver **stands in for Track F** (settle + pay the 5 markets, `write_receipt`, `finalize_match`)
  and restarts the bridge (SIGTERM) when no other match runs, so the bridge sees the Match back on Solana and releases
  the arena. Results label it `harnessSettle.by = "r5 harness (bridge Track F stub)"`: **not the bridge's own settle**.
  `--econ none`: no markets, no drops, the bridge finalizes alone.
- Crown to the vault: checked when the receipt carries the W3c vault flag (the Crown asset's owner = the ArenaVault PDA);
  the v1.2-P build has no vault, so the dry runs report "no Crown (no W3c vault flag)".
- Crank CU: a sample of the latest landed cranks on the WorldAcc (`getSignaturesForAddress` + `getTransaction` on the
  rollup); the crank count comes from the bridge's `match_final` stats.

### 9.4 Dry runs (harness tests, 2026-11-27; NOT evidence)

All `--dry-run`, gateway built `R5_GW_PROFILE=test`, house seats only, pace 1 (real-time), seed 1. Programs:
`v12p` = cp/b-program 161ccc4 programs + arena-cp rush-core, `--features arena,localnet`, sha256 `597710ab…`;
`f746` = cp/e-settle f746af6 (v1.2-P + W3c + CP-07), `--features arena,localnet` built from `git archive f746af6` in a
scratch dir, sha256 `61e2e840…` (1,405,088 B; the lead's deploy snapshot `fall_rush_arena.so` sha256 `59c3cb95…` =
builds.txt @ f746af6 is the non-localnet build: devnet VRF queue, not loadable for this stack). Runs 1–3 are before
the committor clone (S1); 3+ use `--bridge-shim w3c` (B2/B3 stand-in). Each dir holds `run.json` (its commit).

| Run (dir under `docs/proof/a4/r5/`) | Program | Match | Beats (decision) | Gates equal / verify frames ok | P0 | Wall s (create s) | Beat ms p50 / p95 / max | Non-AUTO / AUTO intents | Settle on Solana | Markets / bet / drop |
|---|---|---|---|---|---|---|---|---|---|---|
| `…170347Z-dryrun-final1-3b9bcb2` | v12p | final_only | 38 (26) | 38/38 / 38/38 | 0 | 256 (1.7) | 3,683 / 3,821 / 3,864 | 58 / 9 | **no**: commit failed (S1) | harness-settled (pre-Track F) / yes / yes |
| `…171152Z-dryrun-final2-9327516` | v12p | final_only | 38 (26) | 38/38 / 38/38 | 0 | 267 (3.2) | 3,785 / 4,419 / 5,415 | 58 / 9 | **no** (S1, wrong program guessed) | harness-settled / yes / yes |
| `…175022Z-dryrun-league1-1919d63` | f746 | **full League** | 168 (135) | 168/168 / 168/168 | 0 | 784 (2.1) | 3,626 / 10,888 / 13,341 | 768 / 215 | **no** (S1) → B5 endless retry | bridge settled 5 PAID / yes / yes |
| `…180637Z-dryrun-league2-d781737` | f746 | **full League** | 183 (150) | 183/183 / 183/183 | 0 | 679 (2.0) | 3,161 / 8,729 / 13,635 | 902 / 244 | **Completed, champion 11**, back on Solana, receipt flags 25, xflags 8 (GATED, no VAULT) | bridge 5 PAID / yes / yes (1 in receipt) |
| `…182651Z-dryrun-killmid-6141cfd` | f746 | final_only, kill mid-beat @ beat 15 | 54 (42) | 54/54 / 54/54 | 0 | 199 | 3,718 / 3,854 / 4,520 | 76 / 24 | Completed, champion 2 | 5 PAID / yes / yes |
| `…183231Z-dryrun-killadv-6141cfd` | f746 | final_only, kill advance→gate @ beat 15 | 38 (26) | 38/38 / 38/38 | 0 | 140 | 3,702 / 3,881 / 5,541 | 61 / 9 | Completed, champion 2 | 5 PAID / yes / yes |
| `…183712Z-dryrun-par2-6141cfd` m1 / m2 | f746 | final_only ×2 in parallel (arenas 5 / 6) | 30 (18) / 39 (27) | 30/30, 39/39 | 0 / 0 | 107 / 145 (run 156) | 3,650 / 3,780 · 3,711 / 3,860 | 43 / 9 · 54 / 19 | both Completed | 5 PAID each / yes / yes |

Other numbers (league2): 373 commit txs / 1,450 commit events (batched ≤ 5), 183 reveal txs / 1,450 events, 183 advances,
12,602 cranks (bridge stats), 0 ladder drops (lowest budget 6000), crank CU sample of the last 60 landed cranks max
91,113 / p50 84,416; no gate tick differed from `start_tick + ticks`; refused intents 0. Beat wall time follows game time
at pace 1 (120-tick beats ≈ 4 s; the 240-tick beats of the results phases ≈ 8 s + overhead = the p95).
Kills: `killmid` restarted the bridge in 2.2 s and it resumed `gate:15`, **but at the kill the chain showed commit mask 0
and the gate reached**: the kill landed in the decision window before any commit went out, so it did not exercise
commits / reveals in flight (harness fix below). `killadv`: killed 0.0 s after the advance of beat 15 was seen
(tick 811, gate not reached), restarted in 1.9 s, resumed `crank:15`, the gate was not reached before the restart; one
`BeatAdvanced` event fewer than advances (37 / 38; the gateway reads the gate from the rollup, so no effect on equality).
Crown: no run owed a Crown (see G1), so "Crown to the vault" is untested.

### 9.5 Findings for other tracks (from the dry runs; exact repro)

**B1 (bridge, open): a separate decision-lane payer breaks `request_deal` on the rollup.** With
`BRIDGE_DECIDE_PAYER_KEYPAIR` set (the configuration the bridge asks for: it refuses one key for authority, crank and
decide payer), the create fails at `request_deal: "InvalidWritableAccount"`, retried forever by the gateway (`job_failed`
×N, then the world is never created). Cause: `request_deal` (and `finalize_match`) take the authority **writable**
(`SW(authority)` in `ix.ts`, as the IDL), and the rollup refuses a writable account that is neither delegated nor the
fee payer; the decision lane signs with the decide payer as fee payer. Repro: `scripts/a4-r5.sh <so> --dry-run` with
`BRIDGE_DECIDE_PAYER_KEYPAIR=<another key>` in `~/.config/fall-rush/arena-r5/bridge.env` (first dry run, 2026-11-27
16:59 UTC). Proposed patch: in `bridge.ts`, send the lifecycle instructions whose authority is writable
(`request_deal`, `finalize_match`, and any other `SW(authority)` rollup instruction) on a lane whose payer **is** the
authority, e.g. `new Lane("authority", er, authority, clock, …)` in `app.ts` passed in `Deps` and used by `decide()` for
those names; or make the decide payer the authority by design. The harness works around it by not setting
`BRIDGE_DECIDE_PAYER_KEYPAIR` (decide payer = authority; the crank lane keeps its own payer).

**B2 (bridge, open): no way to run the W3c build from the environment.** `startFromEnv` (`app.ts`) never sets
`cfg.w3c`, so against `cp/e-settle` (f746af6) `join_agent` goes out in the v1.2-P shape (`slot, wallet`, 5 accounts) and
the program, which takes `(slot, wallet, callsign[32])` + the Match last, refuses it. Patch: `w3c: e.ARENA_W3C === "1"`
in `startFromEnv`'s cfg (and in `CONFIG_DEFAULTS` docs).

**B3 (bridge, open): `start_sim` / `start_final` pass no econ accounts.** W3c `gate.rs start_gated_match` calls
`vault::require_econ(arena, id, remaining_accounts)`: remaining = DropQueue PDA, market_0 … market_4 (6114
`BadDropQueue` otherwise). `ix.ts startSim` / `startFinal` build 5 accounts only. Patch: append
`R(a.drops), R(market(id, 0..4))` to both when `w3c` (read-only suffices for the check).

**B4 (bridge, open): no Crown mint retry.** A W3c receipt owes the agent champion's Crown to the ArenaVault
(`what = 13`); the bridge finalizes with `finalize_match` (no Magic Action) and never sends `mint_rewards`, so the
Crown is never minted. Patch: after the Match is back on Solana, as `tools/keeper/econ.ts mintRewards` (cp/e-settle):
when the receipt extension's `xflags & VAULT` and no Crown asset, `econ(MINT_REWARDS, 13)` with
`[match, crown, vault, treasury, assets, mpl-core, system]` on Solana, retried; or use `finalize_match_action`.

The harness runs B2 + B3 as a labelled stand-in (`--bridge-shim w3c`: `tools/arena-bridge/r5/bridge-shim.ts` patches
the three builders, then starts the unchanged bridge) and B4 as a labelled harness mint
(`settle.crownMintByHarness`). Neither counts as the bridge doing it.

**B5 (bridge, open): a failed undelegation turns `finish` into an endless `finalize_match` retry.** When the rollup's
commit of the Match fails after `finalize_match` landed (dry runs 1-3: the committor program missing on the local base,
see S1), the Match on the rollup is already marked undelegating and every retry fails `Custom 3007`
(AccountOwnedByWrongProgram); `persist` retries forever (`finish_retry` attempt 1, 2, … every ≤ 10 s), with no alert
and the arena leased. Repro: any dry run before the committor fix (`docs/proof/a4/r5/*dryrun-league1*/bridge.log`).
Proposed patch: in `finish`, when `finalize_match` fails with 3007 (or its signature already landed), do not resend:
wait for the Match to appear on Solana with backoff, and after N minutes log `ALERT_undelegation_stuck` (the operator
case MagicBlock's commit retry or a support ticket covers).

**S1 (local stack, fixed in the harness): no committor program on the local base.** mb-test-validator 0.14.10 loads
the delegation, VRF, noop, ACL… programs but not MagicBlock's committor `ComtrB2KEaWgXsW1dhr1xYL4Ht4Bjj3gXnnL6KMdABq`;
the Match with its written receipt is committed through buffer accounts, the ER's buffer transaction fails
`ProgramAccountNotFound` (the base transaction's program list read with `getTransaction`), the Match never returns to
Solana. `scripts/w3-local.sh` has the same gap (W3 R4 never wrote a receipt, so its commit did not need buffers). The
harness clones the program read-only from devnet. (A first guess, `CoMtrr6j…`, was wrong: dry run 2.)

**P (program, note):** `cargo build-sbf --features arena,localnet` prints `A function call in method
rush_core::world::drops_case overwrites values in the frame` (both v1.2-P and f746af6 builds); the program ran every
gate equal in the dry runs, but the warning is worth B / A checking (stack frame of `drops_case`).

**G1 (gateway, open): house seats never get a claim key, so a W3c match never owes a Crown.** `arena.rs` builds
`SeatSpec { claim_key: None, callsign: … }` for every seat; W3c sets `xflag::VAULT` only for a champion with a claim key
and an identity (vault.rs CP-02 (1)), so every receipt is NO_CROWN (league2: flags 25, xflags 8 = GATED). R5's "settle
with the Crown to the vault" cannot pass until the gateway passes claim keys for (at least) house seats, or the program
rule changes. Repro: `…dryrun-league2-d781737/m1.json` `settle.receipt`.

### 9.6 What remains for the real R5

1. Merge the program (cp/e-settle) and the bridge fixes (B1–B5; cp/d2-bridge f0994dd carries the bounded finalize
   fallback for B5) into arena-cp; build `--features arena,localnet` from that commit; run **without** `--bridge-shim`
   and without `--dry-run` from a clean tree.
2. G1 (claim keys) or the Crown path stays untested; then the harness checks Crown owner = the ArenaVault PDA and
   mints `what = 13` itself only if the bridge still lacks B4 (labelled).
3. Harness: `--kill mid-beat` must wait until the chain shows a partial commit mask (some, not all, eligible seats
   committed) before the SIGKILL (today: a fixed 50–600 ms delay, which landed before any commit); `--kill` should be
   combinable with `--rounds full`.
4. The gate runs: `--matches 3` (full), `--kill mid-beat`, `--kill advance-gate`, `--parallel 2` (full), gateway built
   `release` (default), the release profile build time added to the lock budget; commit every result dir.
5. Fold S1 (committor program clone) into `scripts/w3-local.sh` for anyone else using the local stack.

## 10. The final program (cp/e-settle `f746af6`: v1.2 + W3c + CP-07), branch `cp/d2-bridge`

The bridge and its emulator follow the final program; each change has a test in `tools/arena-bridge/test/final.test.ts`
(and the IDL check `test/idl.test.ts` against the final IDL read from `f746af6`; v1.1 / v1.2-P stay as legacy checks).

| Change | Bridge | Emulator (the program's rule) |
|---|---|---|
| Gated `start_sim` / `start_final` take `drop_queue, market_0..4` as remaining accounts | `ProgramIx.startSim/startFinal` (W3c) | refused `BadDropQueue` 6114 without them or with another arena's |
| Every crank passes this arena's EventLog | `crank` uses `["ev", arena]` (unchanged) | another arena's EventLog → `BAD_ACCOUNTS` no-op, nothing written |
| W3c is the build | default `w3c: true`, version 1.2; `ARENA_JOIN_LEGACY=1` = v1.2-P `join_agent(slot, wallet)` | `join_agent(slot, wallet, callsign)` + the Match last; argument bytes / account count as the IDL; a wallet needs a callsign (6113); `wallets[slot]`, id16 written |
| `join_agent` arguments | `wallet` = `create.seats[].claim_key` (null → zero), `callsign` = the seat's callsign (the gateway's seat id; default `seat-<slot>`) | |
| A Completed gated match needs its receipt | F's `write_receipt` before finalize (kept); finalize is **`finalize_match_action`** (as run-gated.ts `f746af6`) | `ReceiptNotReady` 6038 without it; `vault::on_receipt` sets VAULT for an agent champion with a claim key and id16 (else NO_CROWN) |
| Vault Crown | after the Match is back on Solana: VAULT and not minted → `mint_rewards` what = 13, owner `["vault", arena]` (base lane, NothingToMint 6039 = done), `CrownToVault` event | the Magic Action mints item 13 at the undelegation (fault `actionMintFails` exercises the retry) |
| CP-07 drop lag | `/world.drop_next` (offset 1467) | advance: `cut = min(drop_next, count)`, `drop_next = count`; zero at the gated start |
| CP-07 drop cut-off / Champion lock | — | `buy_drop` `DropClosed` once `over ≠ 0`; Champion bets `MarketClosed` on a GATED arena while RUSH or `reveal_mask ≠ 0` |
| Abort | `[abort_match, abort_arena]` in one transaction (no crank; kept only for a v1.1 program) | `abort_arena` on a GATED arena sets `over = 2` |

Not changed by the final program and still true: polling, lanes, ladder, stuck verdict, WAL, resume, the gateway
contract. Still open: R5 on the real stack (the emulator is not the program), the two preview tests of the contract
suite (they need a stepping chain).

**Results on `cp/d2-bridge`:** `npm test` twice, **66 / 66** both runs (`docs/proof/a4/final-bridge-tests.txt`; crank
throughput 49.3 and 35.5 distinct/s, 0 duplicates: the second run shared the CPU, 35.5 is close to the 34/s a match
needs, so the H4 floor is a real margin check, not slack). Contract suite at `442c147`: **10 passed, 2 failed**, the
same two preview tests as §6.2 (P0 at beat 0: they need a stepping chain; R5 on the local stack)
(`docs/proof/a4/final-contract-442c147.txt`).

### 10.1 Review of cp/d2-bridge (H1, H2, M3, M4, L5, L6)

Each finding has a test in `test/final-review.test.ts` that failed on `5cb3f98` (`docs/proof/a4/final-review-tests.txt`):
- **H1:** `create.seats` (claim key, callsign) are WAL'd with the match record; a create resumed before `join_agent`
  joins with them (before: wallet 0 / `seat-N`, the Crown lost silently).
- **H2:** the vault Crown is its own WAL'd background step (`crownPending` until `crownDone`, resumed after a restart,
  backoff to 30 s, `ALERT_vault_crown_retry` from the 3rd failure). `Settled` and the arena's release happen as soon
  as the Match is final on Solana. Before finalize the treasury balance is read: below 10,000,000 lamports
  `ALERT_treasury_low` (the Magic Action then skips item 13 and the retry cannot fund the asset).
- **M3:** after `actionAttempts` (3) failed `finalize_match_action`s, plain `finalize_match` (`ALERT_finalize_action_fallback`);
  the Crown then comes from the `mint_rewards(13)` retry.
- **M4:** the Crown step waits `crownWaitMs` (2 s) and re-reads the Match before any `mint_rewards`.
- **L5:** a finalize that landed before a restart is not sent again; `Settled.tx` is its signature (from the WAL).
- **L6:** emulator order and errors as the program (start's `require_econ` before the agent check, with the
  DropQueue / Market `arena` fields; the extension's agent_mask / arena only in `on_receipt`; `receipt.wallets` on
  every `write_receipt`; `mint_rewards` on a delegated Match = 3007; a read-only join Match = 2000, another = 6025; the
  Champion lock after `bet_window`'s OPEN / InvalidSlot checks; the treasury funds Crown assets).
- The crank-throughput test asserts distinct signatures and no duplicates and reports the rate (R5 measures the real
  one; a loaded laptop gave 35.5/s).

## 11. R5 gate (doc 19 Phase B): passed, 28 Nov

Real local MagicBlock stack (mb-test-validator + ephemeral validator + 2 VRF oracles, committor and mpl-core cloned
read-only), the `--features arena,localnet` build (1,405,008 B, sha256 fca9008f…), release gateway built from the run's
tree, 12 house seats per match through the gateway's internal API, no `--dry-run`, no `--bridge-shim` (removed). Each run's
verdict is `summary.json` → `pass` (r5/gates.ts: finished + Completed, display = chain at every gate, P0 = 0, back on
Solana, 5 markets settled, ≥ 1 Chaos Drop landed, kill resumed on a partial mask where asked, Crown gate: VAULT set,
NO_CROWN clear, Crown asset owned by the ArenaVault PDA = the receipt's vault); the driver exits non-zero otherwise.

| Run (dir under `docs/proof/a4/r5/`) | Commit | Matches | Gates equal | P0 | Crown | Kill | Verdict |
|---|---|---|---|---|---|---|---|
| `20261128T034604Z-gate-full3-d0370c7` | d0370c7 | 3 full (champions 0, 11, 5) | 189/189, 203/203, 182/182 | 0 | vault-owned, then claimed with `claim_crown` (3/3) | — | **pass** |
| `20261128T044145Z-gate-killadv-d0370c7` | d0370c7 | 1 full (champion 5) | 195/195 | 0 | vault-owned | bridge SIGKILL at the advance gate, beat 61; resumed | **pass** |
| `20261128T053156Z-gate-killmid-60570ab` | 60570ab | 1 full (champion 10) | 177/177 | 0 | vault-owned | bridge SIGKILL mid-beat 61 with commits of seats 3, 5, 6, 11 on chain and 5 parked; resumed, parked commits landed | **pass** |
| `20261128T045644Z-gate-par2-d0370c7` | d0370c7 | 2 full in parallel (champions 2, 10) | 197/197, 177/177 | 0 | vault-owned | — | **pass** |

Every match bought and landed a Chaos Drop (wind gust, beats 127–151) and settled its 5 markets. Total: 7 full 12-agent
matches, 1,320 gates, all equal, P0 0.

**Failed runs, kept as evidence:** `20261128T022324Z-gate-full3-aca1f63` (m1, m2 passed; m3's create was refused for
20+ min because every `dropq_topup` failed with system error 1: the rent pool was never funded on this stack, W5 R-9;
fixed in d0370c7: set-up funds it and refuses to start otherwise, a top-up that fails 3 times is skipped with an alert,
the econ hold is scoped to this chain's resumable matches, per-run state dirs) and `20261128T042750Z-gate-killmid-d0370c7`
(no kill happened: the gateway sends a beat's commits in one burst, so the chain mask went 0 → full and the harness never
saw a partial mask; fixed in 60570ab: a pass-through proxy parks the held seats' commits in the kill beat — the partial
state is staged by the harness, the kill and resume are real).

**Honest limits:** house seats only (no outside agent in these runs); the partial-commit state for the mid-beat kill is
produced by the harness; local stack, not devnet (Phase F); the Crown is claimable only by the operator's claim key
(FIN-01 [AKASH], "house champion, operator-claimed").
