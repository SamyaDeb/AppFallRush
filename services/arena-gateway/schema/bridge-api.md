# Gateway ↔ bridge job contract v1.2 (for W4)

The W4 bridge (TS, `tools/arena-bridge`, reusing `packages/chain` and `tools/keeper`) turns these jobs into the
`fall_rush_arena` instructions of `docs/arena/interfaces/program-gated.md` (**v1.1** frozen; **v1.2-P** review fixes:
the DropQueue PDA on `advance_beat` and the crank, writable World / EventLog / Match, the deadline extended at the
gate, `Arena.over`) and pushes the program's events back. The gateway's client is `src/chain/bridge.rs`
(`HttpBridge`); the executable reference is `src/chain/refbridge.rs` (this contract over the mock chain,
`src/chain/mock.rs`). Decisions behind v1.2: CP-03 (seat keys), CP-04 (seat jobs, coalescing), CP-05 (arena pool) in
`docs/arena/decisions/CP-DECISIONS.md`.

**The contract suite** is `tests/bridge_contract.rs`. Run it against your bridge:

```bash
cd services/arena-gateway
ARENA_BRIDGE_CONTRACT_URL=http://127.0.0.1:8791 ARENA_BRIDGE_CONTRACT_TOKEN=<token> \
  ARENA_BRIDGE_CONTRACT_GATEWAY=127.0.0.1:8792 \
  CARGO_BUILD_JOBS=2 cargo test --test bridge_contract -- --test-threads=1
```
(`--test-threads=1`: two tests bind `ARENA_BRIDGE_CONTRACT_GATEWAY` to receive the bridge's pushes.)
Lost responses and transient 503s are injected by a fault proxy inside the test (between the gateway's client and
any bridge), so those tests run against an external bridge too. The whole-match test also needs the bridge to push
its events to the test's gateway: set `ARENA_BRIDGE_CONTRACT_GATEWAY=127.0.0.1:8792` and start the bridge with
`ARENA_GATEWAY_URL=http://127.0.0.1:8792` and the same token (without it that one test returns early). §8 lists what
each test needs. Tests that create matches `abort` them at the end, so a pooled bridge gets its arenas back.
**Preview tests need a simulating chain:** `beats_over_http_…` and `full_match_through_…` compare the gateway's
preview with the chain's World at every gate, so a bridge emulator must step the real rush-core (or replay a recorded
match whose seed and intents the test uses); a fixture replay with another seed is a P0 by design.

## 1. Transport
- HTTP/1.1 JSON. Auth both ways: `Authorization: Bearer $ARENA_BRIDGE_TOKEN` (one shared secret, ≥ 16 chars, env
  only). A wrong token: `401`, never retried.
- Encodings: pubkeys **base58**; commitments, salts, seeds **hex**; World bytes **base64** (the canonical bytes at
  `WorldAcc` offset 208, length at 132); intents **24 hex bytes** (12 × `[code, arg as u8]`, AUTO = `00ff`).
- `{m}` in paths = the Match PDA, base58.

## 2. Jobs (gateway → bridge)

| Method | Path | Body | 200 response | Program instruction(s) |
|---|---|---|---|---|
| POST | `/v1/matches` | `{agent_mask, window_ms, final_alive?: u16\|null, seed?: hex32 (local/mock only), seats?: [{slot, claim_key: b58\|null, callsign: string\|null}]}` | `{arena, match, world_account, core_version, seed}` once beat 0 is open | a free arena of the pool (CP-05), `open_lobby`, `set_gate(1, window_ms)`, `join_agent` × seats (custodial seat keys, CP-03), VRF deal, `start_sim` (or `start_final(slots)`, §2.0) |
| POST | `/v1/matches/{m}/commit` | `{beat, slot, commit: hex32}` | `{tx}` | `commit_intent(slot, beat, commit)` signed by the seat key (coalesced, §2.2) |
| POST | `/v1/matches/{m}/reveal` | `{beat, slot, code, arg, salt: hex16}` | `{tx}` | `reveal_intent` (coalesced, §2.2) |
| POST | `/v1/matches/{m}/advance` | `{beat}` | `{tx}` once `advance_beat(beat)` landed | `advance_beat(beat)` **alone in its transaction, with the DropQueue PDA** (v1.2 P2), then crank to the gate (`crank(budget)` with World / EventLog / Match writable and the DropQueue at index 21, v1.2 P1 / P3) |
| POST | `/v1/matches/{m}/abort` | `{reason}` | `{tx}` | **(v1.2)** `abort_match` + `abort_arena` in **one** transaction (program-gated.md v1.2 §5), then the abort procedure (markets refund, `finalize_match`). Idempotent per match; push `Aborted` (§5) |
| GET | `/v1/matches/{m}/deadline?beat=b&wait_ms=n` | — | `{ready: true}` once `now_slot ≥ beat_deadline_slot` of `b` (or `Arena.beat ≠ b`), else `{ready: false}` after `wait_ms` | — (watchdog) |
| GET | `/v1/matches/{m}/gate?beat=b&wait_ms=n` | — | `{ready: true, world: World}` once `Arena.beat == b + 1` and `gate_reached` — **optional** (the gateway does not call it, §2.1) | — |
| GET | `/v1/matches/{m}/world` | — | `World` (current) | — |

`World` = `{core_version, beat, gate_reached, gate_tick, world_b64, cur_intents, live_mask, auto_mask, elig_mask,
drop_cut, drops, world_account, deadline_slot, slot, slot_ms, over}`:
- `beat` = `Arena.beat` (the beat open for decisions); `cur_intents` the running / last beat's `Arena.cur_intents`;
  `drop_cut` = `Arena.drop_cut`; `drops` = the match's DropQueue purchases (kinds, hex, in order);
- **(v1.2)** `deadline_slot` = `Arena.beat_deadline_slot` (account offset 1448; extended at the gate, v1.2 P4),
  `slot` = the slot the accounts were read at (`getMultipleAccounts` `context.slot`), `slot_ms` = `Arena.slot_ms`
  (offset 1426), `over` = `Arena.over` (offset 1560: 0 running, 1 DONE, 2 aborted). Missing = 0 = unknown (a v1.1
  bridge); the gateway then uses its configured window.
- **Other fields are ignored:** a bridge may add more (e.g. `tick`, `part`, `phase`, `commit_mask`, `reveal_mask`
  for its own tooling); the gateway does not read them and they are not part of the contract.
- **The gateway refuses `core_version ≠ 3`** at create (`GatedStart` / the create response), at every World read of
  a beat, and on restore.

### 2.0 `create` details
- **Seed:** `seed` in the response (and `GatedStart.seed`) is the VRF seed the program dealt, read from
  `Match.vrf_seed` after the deal. The request's `seed` is for the local stack / mock only; a devnet bridge ignores it.
- **`final_alive` (rounds `final_only`):** a u16 mask of exactly **3** slots, each < 12, all inside `agent_mask`. The
  bridge calls `start_final(slots: [u8; 3])` with the set bits **in ascending order** (mask `0b1011` → `[0, 1, 3]`).
  A mask with another bit count or a slot ≥ 12 is refused before any transaction: `409 GateBadArg`. If the program
  refuses it anyway: `InvalidChampion` 6011 (not 3 distinct slots) or `SlotNotAlive` 6006 (a slot ≥ 12).
- **`seats` (v1.2):** one entry per agent seat, for `join_agent` (W3c settlement, program-gated.md v1.2-W3c §12):
  `slot` (inside `agent_mask`), `claim_key` (the agent's Crown claim key, base58, or null) and `callsign` (1–32 bytes
  of `[A-Za-z0-9_-]`, or null). A `claim_key` requires a non-null callsign. Anything else: `409 GateBadArg`. The
  gateway sends the seat id as the callsign and `claim_key: null` (agent registration carries no claim key yet);
  until W3c the bridge may ignore both (the v1.1 `join_agent` takes neither). `seats` may be absent or empty (a v1.1
  gateway): every `agent_mask` seat is joined without them.
- **Time:** a create can take tens of seconds (arena reuse, joins, VRF). The gateway allows **6 attempts × 60 s per
  request** under **one** Idempotency-Key; the bridge joins a retry onto the create still in flight (§3 rule 7)
  instead of starting a second one. No 202 / polling. A bridge that holds a create request for 25 s and then answers
  `503` fits: the gateway retries the 503 at once (100 ms … 2 s backoff) with the same key and joins the create in
  flight, so the total budget is ≈ 6 × 25 s ≈ 2.5 min of holds. `503 Busy` (no free arena in the pool, CP-05) is
  retried the same way, then reported as a failed create.

### 2.1 Reading the World: polling, never the subscription (doc 17 §8)
- On devnet the rollup's account subscription delivered ~1.2 complete ticks/s with gaps up to 2.7 s; 10 Hz polls gave
  6.6 complete Worlds/s (FallRush `7d93788`). **The bridge must read `Arena` / `WorldAcc` by polling**
  (`getAccountInfo` / `getMultipleAccounts`, `processed`, every 150 ms, one request in flight: `packages/chain`
  `rollup.ts` with `accountPollMs: 150`), never by an account subscription alone — for its crank loop's "gate
  reached" check and for `/world`.
- **The gateway** finds a gate by polling, too: with `ARENA_ER_RPC_URL` it reads `Arena` + `WorldAcc` from the rollup
  itself (`getMultipleAccounts`, 150 ms, `src/chain/rpc.rs`; offsets program-gated.md §2.1), so the P0 check does not
  depend on the bridge; without it, it polls the bridge's `/world` every 150 ms. The gate of beat `b` is **exactly**
  `Arena.beat == b + 1 && gate_reached`; `Arena.beat > b + 1` means someone advanced the next beat (a watchdog) and
  the gateway resyncs from the chain, never a P0. `deadline` with an RPC: the gateway compares `getSlot` with
  `Arena.beat_deadline_slot`.

### 2.2 Seat jobs: concurrent per-seat jobs, coalesced by the bridge (v1.2, CP-04)
- **Gateway:** for a beat it sends **all** its commit jobs at once (one per seat, concurrently), waits for all of them,
  then sends all its reveal jobs at once, then `advance`. (v1.1 sent and awaited them one at a time: ~24 serial round
  trips per RUSH beat.)
- **Bridge:** queues seat jobs per match and beat and **flushes a transaction at 5 commits** (with the bridge's fee
  payer; seats hold no SOL) **or 12 reveals, or ≤ 30 ms after the first queued job**, whichever comes first.
  `advance_beat` always goes alone. Per RUSH beat of 12 seats: 3 + 1 + 1 = 5 transactions.
- **Per-seat outcome:** each job's response is its own instruction's outcome. Seats coalesced into one transaction
  share its `tx` signature. If a coalesced transaction fails because of one instruction, the bridge sends the others
  again without it (a transaction is all-or-nothing) and answers the failing seat with its error; one seat's refusal
  never fails another seat's job.
- **Commit idempotency:** a commit whose seat ring already holds a record for that beat answers **200** when the
  record's commitment equals the requested one (whatever the Idempotency-Key cache says: e.g. after a bridge restart
  lost the cache, the program's `AlreadyCommitted` 6104 for the same value is a 200) and **`409 CommitMismatch`**
  when it differs, with the ring's commitment: `{"error": {"name": "CommitMismatch", "existing": "<hex32>"}}`. The
  gateway first checks whether `existing` is its own commitment from before a restart (its salts are deterministic:
  it tries every `(code, arg)` under the seat's salt) and, if so, reveals that intent. Otherwise the seat key signed
  a commitment the gateway did not ask for: a P0, the gateway calls `abort`. (The gateway also writes each beat's
  intents to disk before its commits go out, so after a restart it normally re-sends the same commitments.) A v1.2
  bridge never returns `AlreadyCommitted` for a commit job.
- **What the gateway does with each seat answer** (none of these is a beat error):

  | Job | Answer | Gateway |
  |---|---|---|
  | commit | `CommitClosed` 6105, `SessionInvalid` 6027, `Unauthorized` 6000, transport (503 / timeout after retries) | the seat plays AUTO this beat |
  | commit | `SlotOut` 6103 | the seat is out (narrower `elig_mask`): skipped |
  | commit | `CommitMismatch` with `existing` = its own commitment (a restart) | reveal that intent |
  | commit | `CommitMismatch` otherwise | P0: `abort`, stop the match |
  | reveal | `RevealNotOpen` 6108 | sent again once the deadline passed (reveals open at the deadline), then AUTO if still refused |
  | reveal | transport, `NoCommit` 6106 | the seat plays AUTO |
  | reveal | `BadRevealHash` 6107, `SessionInvalid` 6027, `Unauthorized` 6000 | the seat plays AUTO (logged) |
  | reveal | `AlreadyRevealed` 6109 | landed (a retry) |
  | any | `WrongBeat` 6101 with `expected = beat + 1` | the advance already landed: the gateway previews from the chain's `cur_intents` |
  | any | `WrongBeat` with `expected > beat + 1` | resync from the chain World |
  | any | `MatchOver` 6112, `GateOff` 6100 | the match is over / aborted: the gateway stops it |
  | advance | `DecisionOpen` 6111 | `deadline`, the refused reveals again, then `advance` again |
- **Optional, not built (future):** `POST /v1/matches/{m}/commit_batch` `{beat, seats: [{slot, commit}]}` and
  `reveal_batch` `{beat, seats: [{slot, code, arg, salt}]}` answering `{results: [{slot, tx} | {slot, error}]}`. Not
  part of v1.2: no test covers them and the gateway does not send them.

## 3. Idempotency and retries (the rules both sides rely on)
0. **Auth:** `401` / `403` means the bridge refused the gateway's token: a configuration error. The gateway never
   retries it, never reads it as a transport failure or a seat AUTO: it alerts (`bridge_auth`) and stops the match.
1. Every mutating job carries `Idempotency-Key`, a pure function of the job: `create:<nonce>`,
   `commit:<m>:<beat>:<slot>`, `reveal:<m>:<beat>:<slot>`, `advance:<m>:<beat>`, `abort:<m>`.
2. **The bridge stores the response of every applied job (200) under its key, with the request body**, and returns
   it for a later request with that key **and the same body**, without applying again. Keep keys for the match's
   lifetime. A key seen with **another body** is evaluated again (for a commit: §2.2, `CommitMismatch`).
3. **Refusals are not stored**: a program error depends on the state at that moment (`RevealNotOpen` before the
   last commit, `DecisionOpen` before the deadline, …), so the same job sent again is evaluated again.
4. Program errors → `409` with `{"error": {"code": 61xx | 60xx, "name": "<Error>", "expected"?: u32}}` (§4).
   Unknown match → `404 {"error": {"name": "UnknownMatch"}}`. RPC / rollup trouble → `503` (or `429`).
5. The gateway retries `503`, `429`, `408`, timeouts and connect errors (6 attempts, 100 ms doubling to 2 s), never
   a `4xx` program error. A job that lands but whose response is lost is therefore retried with the same key (rule 2
   makes that safe). Commit / reveal values are deterministic (HMAC salts), so a retry carries the same values.
6. Long-polls (`deadline`, `gate`) return `{ready: false}` after `wait_ms` (≤ 30 s); the gateway polls again.
7. **(v1.2) In-flight join:** a request whose key is still being applied waits for that application and returns its
   result (a create retried after a client timeout must not start a second match).
8. **(v1.2) The gateway's own bounds:** each beat attempt is bounded (request timeouts, 180 s per gate / deadline
   wait, and a gate wait ends at once when the World shows `over = 2`); every attempt reads `/world` first. After 8
   attempts of one beat the gateway gives the match up: it sends `abort` (alert `beat_stuck`) and ends the run. The
   bridge's own stuck verdict (A4 §4) may abort it first; both are idempotent.

## 4. Errors
`code` is the Anchor error code; **`name` is authoritative** when both are present (a bridge that sends
`{"code": 6104, "name": "CommitMismatch"}` means `CommitMismatch`); the code is used only when the name is missing or
unknown.

| Code | Name | Where |
|---|---|---|
| 6100 | `GateOff` | arena not gated / aborted (`abort_arena`) |
| 6101 | `WrongBeat` (+ `expected` = `Arena.beat`) | commit / reveal / advance |
| 6102 | `NotAgentSeat` | |
| 6103 | `SlotOut` | commit for a seat outside `elig_mask` |
| 6104 | `AlreadyCommitted` | program only: the bridge maps it to 200 or `CommitMismatch` (§2.2) |
| 6105 | `CommitClosed` | commit after the deadline |
| 6106 | `NoCommit` | reveal without a commit |
| 6107 | `BadRevealHash` | |
| 6108 | `RevealNotOpen` | reveal before every elig seat committed and before the deadline |
| 6109 | `AlreadyRevealed` | |
| 6110 | `GateNotReached` | |
| 6111 | `DecisionOpen` | advance before the deadline with a live seat not revealed |
| 6112 | `MatchOver` | (v1.2 P6) commit / reveal / advance after DONE or after a crank saw the Match Aborted |
| 6113 | `GateBadArg` | `set_gate` / `join_agent` / create arguments (incl. a bad `final_alive`) |
| 6114 | `BadDropQueue` | (v1.2) `advance_beat` without the DropQueue PDA: a bridge bug |
| 6000 | `Unauthorized` | session / authority |
| 6005 | `InvalidSlot` | join |
| 6006 | `SlotNotAlive` | `start_final` slot ≥ 12 |
| 6011 | `InvalidChampion` | `start_final` not 3 distinct slots |
| 6024 | `AlreadyJoined` | join |
| 6025 | `BadArenaState` | start / join on an arena in the wrong state |
| 6027 | `SessionInvalid` | session token (agent seats use custodial keys since CP-03; kept for completeness) |
| — | `CommitMismatch` (+ `existing`: hex32) | (v1.2, the bridge's own; 409, no code) another commitment in the seat's ring (§2.2) |
| — | `UnknownMatch` | 404 |

The 6115 / 6116 errors of program-gated.md v1.2-W3c (`claim_crown`) are not gateway jobs.

## 5. Events (bridge → gateway): `POST {gateway}/internal/v1/chain-events`
One JSON object or an array; `401` without the token, `422` for an unknown shape. Retry on failure.
**Raw logs:** instead of decoding, the bridge may forward a program log line as
`{"kind":"ProgramData","m":{"arena","match"},"data":"Program data: <base64>","tx":"<sig>"}`; the gateway decodes it
per program-gated.md §8 (`src/chain/events.rs`, checked against the IDL). `GatedStart` is not needed this way (the
create response carries the seed). `Aborted` and `Settled` have **no program event**: the bridge builds them.
```json
{"kind":"GatedStart","m":{"arena":"<b58>","match":"<b58>"},"agent_mask":4095,"core_version":3,"seed":"<hex32>"}
{"kind":"IntentCommitted","m":{…},"beat":9,"slot":3,"commit":"<hex32>","tx":"<sig b58>"}
{"kind":"IntentRevealed","m":{…},"beat":9,"slot":3,"code":14,"arg":1,"tx":"<sig>"}
{"kind":"BeatAdvanced","m":{…},"beat":9,"start_tick":4321,"deadline_slot":123456,"live_mask":4095,"auto_mask":0,"intents":"<24 hex bytes>","drop_cut":0,"tx":"<sig>"}
{"kind":"GateReached","m":{…},"beat":9,"tick":4380,"deadline_slot":123656}
{"kind":"Aborted","m":{…},"tx":"<sig or empty>"}
{"kind":"Settled","m":{…},"champion":3,"tx":"<sig>"}
```
- `GatedStart.seed` = `Match.vrf_seed` (§2.0).
- `BeatAdvanced.deadline_slot` = the event's value: the deadline of beat `beat + 1` **at advance**. Since v1.2 P4 the
  gate extends it; the current value is `World.deadline_slot` (the account).
- `GateReached.deadline_slot` (v1.2, optional): the bridge's reading of `Arena.beat_deadline_slot` at the gate (the
  program event has no such field; a forwarded `ProgramData` line gives 0 = not given). The account stays the
  authority: the gateway takes the window from `World.deadline_slot`.
- The gateway accepts `Aborted` (and `GateReached.deadline_slot`) since v1.2; a v1.1 gateway answers `422` for
  `Aborted` (drop it with a log line, as for any unknown shape).
- **`Aborted`** (v1.2): push it once, when the bridge sees any of: `Match.status == Aborted`, `Arena.over == 2`, the
  arena status ABORTED, or its own `abort` job landed (`tx` = that transaction; empty when the bridge only observed
  the state). The gateway stops driving the match and ends it without a champion (phase `ended`), also when its
  driver had already stopped; runs count as finished. If the push is lost, the gateway still sees `over = 2` on its
  next World read.
- **`Settled`:** push it once `finalize_match` landed for a Completed match (`champion` = the director's champion
  slot, read from the Match / World; `tx` = the finalize transaction).
- `tx` is what the spectator's "✓ on Solana" ticker shows (frames.md `chain` messages: commit / reveal / advance,
  `settle`, `abort`). Runs (Byte, house, caster) report `status: finished` once `Settled` or `Aborted` arrived (or
  120 s after the director's DONE without it).

### 5.1 v1.3 events (accepted since the gateway's frames.md v1.1)
The crowd / Crown pushes the bridge already builds (markets.md §9.3, bridge `crowd.ts`, `bridge.ts` crown loop) are
accepted instead of `422`:
```json
{"kind":"MarketsOpened","m":{…},"tx":"<sig>","markets":["<b58>" × 5],"drop_queue":"<b58>"}
{"kind":"DropBought","m":{…},"index":0,"kind_id":2,"by":"<b58>","tick":5123,"beat_seen":41}
{"kind":"MarketsSettled","m":{…},"markets":[{"k":0,"status":3,"label":1,"refund":0,"winners":8,"pool":"…","winning_stake":"…","bets":3}, {"k":1,"status":null}],"txs":["<sig>"]}
{"kind":"CrownToVault","m":{…},"asset":"<b58>","vault":"<b58>","tx":"<sig or empty>"}
{"kind":"EconCommitted","m":{…},"txs":["<sig>"],"topup":"…","accounts":[…]}
```
They feed the spectator messages `market`, `chaos` and `crown` (frames.md v1.1); `EconCommitted` is accepted and not
shown. With `ARENA_ER_RPC_URL` set, the gateway reads the 5 Markets named by `MarketsOpened` after every beat for the
live odds (read-only).

## 6. What the gateway does per beat (for reference)
`commit` × the chain's `elig_mask` (concurrent) → `reveal` × committed (concurrent) → `advance` (on `DecisionOpen`:
`deadline`, the refused reveals again, `advance`) → `world` (`cur_intents`, drop cut) → preview **with the chain's
`cur_intents`** → poll the gate (exactly `beat + 1`) → compare `core_version`, `cur_intents`, `gate_tick` and the raw
World bytes; any difference is a P0 (alert line, spectators get `reload`, the chain bytes win). A retry of a beat
reads `Arena.beat` first and, if the advance already landed, goes straight to the preview. The local decision window
of the next beat closes at the chain's `deadline_slot` minus a margin (1.5 s by default) when the World carries the
slots (beat 0: the deadline `start_sim` set). Before a beat's commits go out its validated intents are written to the
gateway's store; a restart before the advance re-sends the same commitments. Untrusted World data is checked: an
unknown map, `cur_intents` that are neither AUTO nor valid on the gate World, or a purchase list shorter than
`drop_cut` (re-read) never reach the preview. Restart: `world`, and if the chain ran one beat past the gateway's log, the gate of that beat (its
`cur_intents` replay it); further ahead, the chain World is loaded (a resync, recorded as such).

## 7. What the bridge must provide (checklist for W4)
- Seat jobs per §2.2 (coalesced, per-seat outcomes, commit idempotency by ring comparison, `CommitMismatch`).
- `abort` (§2), `Aborted` / `Settled` events built from the accounts (§5), `BeatAdvanced.deadline_slot`.
- `World` with `deadline_slot`, `slot`, `slot_ms`, `over` (§2), read by polling (§2.1).
- `final_alive` → `start_final([u8; 3])` ascending, refusals per §2.0; `seed` from `Match.vrf_seed`.
- The v1.2-P transaction shapes: DropQueue PDA on every `advance_beat` and at index 21 of every crank; World /
  EventLog / Match writable on the crank.
- Error mapping per §4; idempotency per §3 incl. the in-flight join.

## 8. Contract suite tests and what they need
| Test | External bridge |
|---|---|
| `contract_program_rules_and_error_mapping` | runs |
| `contract_v1_2_concurrent_seat_jobs_and_commit_mismatch` | runs |
| `contract_v1_2_world_fields_final_alive_and_abort` | runs (the `Aborted` push is checked with `ARENA_BRIDGE_CONTRACT_GATEWAY`) |
| `a_wrong_token_fails_loudly` | runs |
| `retries_after_a_lost_response_are_idempotent` | runs (lost responses / 503s from the test's fault proxy) |
| `full_match_through_the_http_bridge_with_pushed_events` | runs with `ARENA_BRIDGE_CONTRACT_GATEWAY` + the bridge's `ARENA_GATEWAY_URL`, else returns early; needs a simulating chain |
| `beats_over_http_with_a_lost_advance_response_stay_verified` | runs (fault proxy; `ARENA_BRIDGE_CONTRACT_BEATS`, default 40); needs a simulating chain |
| `the_world_is_polled_every_150_ms`, `full_match_verified_from_the_rollup_rpc` | always the reference bridge + mock RPC |
| `rpc_layout_round_trip`, `error_mapping_round_trip`, `no_account_subscription_in_the_gateway` | local, no bridge |

## Changelog
- v1 (2026-11-25): first version, with the reference bridge and the contract suite.
- v1.1 (2026-11-26): `world_account` in the create and `/world` responses; §2.1 polling rule (doc 17 §8); the `gate`
  long-poll becomes optional. Addendum 2026-11-27: `ProgramData` raw log events (§5).
- **v1.2 (2026-11-27)** — review G6 / G7, decisions CP-03 / CP-04 / CP-05:
  - §2.2 seat jobs: the gateway sends a beat's commits concurrently, then its reveals; the bridge coalesces (5
    commits with its fee payer / 12 reveals / ≤ 30 ms; advance alone); per-seat outcomes; seat refusals are never
    beat errors. `commit_batch` / `reveal_batch` documented as optional future, not built.
  - Commit idempotency by ring comparison: 200 for the same commitment, new `409 CommitMismatch` for another (P0 →
    abort). The gateway no longer reads `AlreadyCommitted` as "ours".
  - New job `abort` (`abort_match` + `abort_arena` in one transaction, then the abort procedure).
  - Events: `Aborted` (new) and `Settled` built by the bridge from the accounts; `BeatAdvanced.deadline_slot`;
    `GatedStart.seed` = `Match.vrf_seed`.
  - `World`: `deadline_slot`, `slot`, `slot_ms`, `over`. Gates are exactly `Arena.beat == b + 1`; further ahead is
    a resync, not a P0.
  - Errors: 6112 `MatchOver` (v1.2 P6 meaning), 6114 `BadDropQueue`, the reused 60xx (`Unauthorized` 6000,
    `InvalidSlot` 6005, `SlotNotAlive` 6006, `InvalidChampion` 6011, `AlreadyJoined` 6024, `BadArenaState` 6025,
    `SessionInvalid` 6027).
  - `final_alive` → `start_final([u8; 3])` (ascending), refused with `GateBadArg` / `InvalidChampion` /
    `SlotNotAlive`.
  - Idempotency: the stored response is tied to the request body; in-flight join; create = 6 × 60 s under one key.
  - Transaction shapes of program-gated.md v1.2-P (DropQueue PDA, writable crank accounts).
  - `create.seats` (`slot`, `claim_key`, `callsign`) for W3c's `join_agent`; the 25 s create hold + 503 fits the
    gateway's retries; extra `/world` fields are ignored; `GateReached.deadline_slot` (optional).
  - Review fixes (2026-11-27, later): `CommitMismatch.existing` (restart recovery); name authoritative over code;
    `401` = `BridgeAuth`, never retried; reveal `BadRevealHash` / `SessionInvalid` / `Unauthorized` = AUTO; gate waits
    end on `over = 2`; a stuck give-up sends `abort`; `final_alive` / `create.seats` refusals are `GateBadArg` before
    any transaction (contract-tested); `a_wrong_token_fails_loudly`.
  - The contract suite: three new tests (two run against an external bridge), and the lost-response and whole-match
    tests now run against an external bridge (fault proxy in the test; `ARENA_BRIDGE_CONTRACT_GATEWAY`); matches are
    aborted at the end of each test (pooled bridges), §8.
