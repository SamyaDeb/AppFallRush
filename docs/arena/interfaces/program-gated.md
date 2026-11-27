# Interface: `fall_rush` gated mode (Arena W3)

> **DRAFT v1.2 (2026-11-27), not frozen.** Two parts with different status:
> - **v1.2-P (review fixes P1–P8, P11 doc):** built and tested on `cp/b-program` (A3 §10). Stable enough to code
>   against; a change from here gets a changelog line.
> - **v1.2-W3c (P9 settlement: §12, the `join_agent` `callsign` argument + `match_account`, errors 6115 / 6116,
>   event `CrownClaimed`):** built and tested on `cp/e-settle` (design ruling CP-02: data-less vault PDA, record in
>   the receipt extension, claim key = `join_agent`'s `wallet`, authority-bound and disclosed). Not in the
>   `cp/b-program` build, where `join_agent` keeps its v1.1 signature `join_agent(slot, wallet)`.

**Version:** v1.2 DRAFT · 2026-11-27 · v1.1 frozen 2026-11-26, v1 2025-11-25. What changed: changelog at the end;
every v1.1 rule is marked **(v1.1)**, every v1.2 rule **(v1.2)**. **Breaking for transaction builders only** (the
bridge): `advance_beat` needs the DropQueue PDA, the crank needs World / EventLog / Match writable (and the
DropQueue at a drop beat's first tick), (W3c only) `join_agent` gains an argument and an account. No account offset,
event layout or error code of v1.1 moved; a v1.1 *reader* (the gateway) keeps working.
**Frozen:** Akash accepted decisions G-1…G-7 (§9) as drafted. Any change bumps the version and gets a changelog line at
the end of this file.
**Readers:** W2 gateway (commit / reveal / preview / chain compare), W4 bridge (job driver), W6 spectator (core version).

Gated mode exists only in the **Arena build** (`--features arena`, its own program ID). The live build (feature off)
has none of this: no new instruction, no new account bytes, no behaviour change (checked by comparing the feature-off
`.so` before and after W3).

## 1. Program ID and build

| | Live (`fall_rush`) | Arena (`fall_rush_arena`) |
|---|---|---|
| Program ID | `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4` (never touched) | **`7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`** (keypair in `programs/target/deploy/fall_rush_arena-keypair.json`, gitignored; backup outside the repo) |
| IDL | `programs/target/idl/fall_rush.json` | **`docs/arena/interfaces/fall_rush_arena.json`** (committed; `bash scripts/w3-idl.sh`: `anchor idl build -p fall_rush -- --features arena`, plus the gated errors 6100–6114, which Anchor's one-error-enum IDL builder leaves out) |
| Source | `programs/fall_rush` | same crate; `declare_id!` under `#[cfg(feature = "arena")]` |
| Build | `anchor build` (unchanged) | `cargo build-sbf --manifest-path programs/fall_rush/Cargo.toml --features arena --sbf-out-dir programs/target/arena`, copied to `programs/target/deploy/fall_rush_arena.so` |
| VRF identity, PDAs | derived from the live ID | derived from the Arena ID (all PDAs differ; no account is shared with the live program) |

Seeds are unchanged (`["arena", id]`, `["world", arena]`, `["in", arena, slot]`, `["ev", arena]`, …), under the Arena ID.

## 2. Accounts (Arena build)

Existing structs are **not** modified. Gated state lives in a fixed **tail** after each existing struct, so every
existing offset (and the `packages/chain/config/*.json` tables) stays valid. New accounts are created at the full size
by `init_arena` / `init_input` before delegation, so no realloc is ever needed.

### 2.1 `Arena` account: 1,624 B = 8 disc + 1,424 `Arena` (unchanged) + 192 `ArenaGate`

| Acct offset | Field | Type | Meaning |
|---|---|---|---|
| 1432 | `gate_mode` | u8 | 0 = REALTIME (today's behaviour), 1 = GATED |
| 1433 | `gate_reached` | u8 | 1 = the World is paused at a beat boundary (tick/crank are no-ops) |
| 1434 | `agent_mask` | u16 LE | agent seats (bot seats with `sf::AGENT`, intents from this program) |
| 1436 | `beat` | u32 LE | the beat **open for decisions** (commits / reveals); the running beat is `beat − 1` |
| 1440 | `gate_tick` | u32 LE | World tick at the last gate (the tick the open beat starts from) |
| 1444 | `window_slots` | u32 LE | decision window in rollup slots (`set_gate`) |
| 1448 | `beat_deadline_slot` | u64 LE | end of the decision window of `beat` |
| 1456 | `commit_mask` | u16 LE | slots committed for `beat` |
| 1458 | `reveal_mask` | u16 LE | slots revealed for `beat` |
| 1460 | `elig_mask` | u16 LE | `agent_mask & dir.alive` **of the gate World (v1.1)**: set at the start and refreshed when a gate is reached (and again at advance, same value). The seats that may commit for `beat` |
| 1462 | `live_mask` | u16 LE | agent seats in play at the last gate (RUSH and `rules::simulates`); 0 outside RUSH |
| 1464 | `auto_mask` | u16 LE | live seats of the running beat that play AUTO (no reveal, or invalid intent) |
| 1466 | `drop_cut` | u8 | Chaos Drops: `DropQueue.count` taken at the last advance (§6) |
| 1467 | `drop_next` | u8 | **(v1.2 CP-07)** `DropQueue.count` announced at the last advance: it enters the World at the next beat's first tick (one-beat lag; `drop_cut` takes only what was announced before) |
| 1468 | `cur_intents` | [[u8; 2]; 12] | the running beat's intents per slot (`Intent::to_bytes`: code, arg as u8); AUTO = `[0, 0xFF]` |
| 1492 | `mark_tick` | u32 LE | `BeatMark` of the running beat (taken at the gate) |
| 1496 | `mark_wave` | i32 LE | |
| 1500 | `mark_phase` | u8 | |
| 1501 | `mark_floor` | [u8; 12] | |
| 1513 | `_pad1` | [u8; 7] | |
| 1520 | `beat_open_slot` | u64 LE | slot of the last advance (latency measurement) |
| 1528 | `vault` | Pubkey | reserved (W3c derives the vault from the arena: `["vault", arena]`, §12); zero |
| 1560 | `over` | u8 | **(v1.2, P6)** 0 running; 1 the gated tick reached the director's DONE; 2 a crank saw the Match Aborted, or `abort_arena` on a GATED arena. When set, commit / reveal / advance fail `MatchOver` (6112) |
| 1561 | `_reserved` | [u8; 63] | zero |

### 2.2 `InputBuf` account: 568 B = 8 disc + 240 `InputBuf` (unchanged) + 320 intent ring

Ring of 8 `IntentRec` (40 B each) at account offset **248**; record of beat `b` at index `b % 8`
(account offset `248 + 40 · (b % 8)`).

| Rec offset | Field | Type | Meaning |
|---|---|---|---|
| 0 | `beat` | u32 LE | beat of this record |
| 4 | `commit` | [u8; 32] | commitment (§3) |
| 36 | `code` | u8 | revealed intent code (valid only when `state == 2`) |
| 37 | `arg` | i8 | revealed intent arg |
| 38 | `state` | u8 | 0 empty, 1 committed, 2 revealed |
| 39 | `_pad` | u8 | |

A record counts for beat `b` only when `rec.beat == b && state ≥ 1`. `open_lobby` zeroes the rings it is passed and
**(v1.2, P5)** `join_agent` zeroes the joining seat's ring, so no record of an earlier match survives into a new one
even when `open_lobby` was not passed every InputBuf (every seat that can commit went through `join_agent` in this
lobby). An InputBuf of the pre-Arena size (248 B, no ring) cannot hold an agent seat: `join_agent` fails
`GateBadArg` (6113) on it (`open_lobby` skips its ring silently). Every InputBuf of a gated arena must come from the
Arena build's `init_input` (568 B); there is no realloc path.

`WorldAcc` and `EventLog`: unchanged (2,256 B / unchanged). `WorldAcc.core_version` (offset 142, u16 LE) = **3**.

## 3. Commitment (exact)

```
commit = sha256( "fallrush-arena-intent-v1"      24 B ASCII, no terminator
               ‖ arena                            32 B  Arena PDA
               ‖ match                            32 B  Match PDA (= Arena.match_account at commit time)
               ‖ slot                              1 B  u8
               ‖ beat                              4 B  u32 LE
               ‖ code                              1 B  u8
               ‖ arg                               1 B  i8 (two's complement)
               ‖ salt )                           16 B  random, secret until reveal
```
111 bytes, all fields fixed width. The program recomputes it in `reveal_intent` with the `sha256` syscall.
Slot and beat in the hash: a seat cannot copy a rival's commitment and reveal the rival's values as its own, and a
commitment cannot be replayed into another beat or match. The salt must come from a CSPRNG (intents are a small space).

## 4. Instructions (Arena build only)

All return Anchor errors (`ArenaError`, §7) except `tick` / `crank`, which never fail.

### `set_gate(gate_mode: u8, window_ms: u32)`
Signer: arena authority. Accounts: `authority` (signer), `arena` (mut). Arena not RUNNING.
`gate_mode` ∈ {0, 1}; `window_ms` 0 → 10,000; `window_slots = ceil(window_ms / Arena.slot_ms)`.
**(v1.2, P7)** REALTIME is refused (`GateBadArg`) while `agent_mask ≠ 0` (call it after `open_lobby`, which clears
the agent seats). **(v1.2, P8)** GATED is refused while `human_mask ≠ 0`.

### `join_agent(slot: u8, wallet: Pubkey)` (v1.1 signature; v1.2-P; replaced in v1.2-W3c, below)
Signer: arena authority. Accounts: `authority` (signer), `arena` (mut), `input` (mut, `Arena.inputs[slot]`),
`seat` (the seat key; not a signer), `session_token` (optional `SessionTokenV2`).
Arena in LOBBY and GATED; slot free (`human_mask | agent_mask` bit clear); seat key not already an owner.
With a token: the join_lobby checks (target program, `session_signer == seat`, `authority == wallet`, seeds, not
expired). Effect: `InputBuf.owner = seat`, `.token = token or default`, `Arena.owners[slot] = seat`,
`agent_mask |= 1 << slot`, **(v1.2, P5) the seat's intent ring zeroed**. `wallets[]` (v1.2-P only; W3c writes `wallets[slot]`, below) / `human_mask` untouched: in
the World an agent seat is a bot seat (roster entry `bot:<slot>`).

**v1.2-W3c (built on `cp/e-settle`):** `join_agent(slot: u8, wallet: Pubkey, callsign: [u8; 32])` with one more
account, last: `match_account` (mut, = `Arena.match_account`, Match in Created / Dealing / Dealt). In this build
`wallets[]` **is** written: `wallet` = the agent's Crown claim key → `Arena.wallets[slot]` (every other read of
`wallets[]` is guarded by `human_mask`, so roster, World and the human paths do not change; `write_receipt` copies it
into `receipt.wallets`). `callsign` = 1–32 bytes of `[A-Za-z0-9_-]` zero-padded, or all zero = none; **a non-zero
`wallet` needs a callsign** (else `GateBadArg`: CP-02, no Crown nobody can claim). `id16 = sha256("fallrush-arena-
agent-v1" ‖ callsign)[..16]` is written into the Match's receipt extension (§12). A session-token seat has
`wallet` = the token's authority, so it needs a callsign too.

### `start_sim()` (existing instruction; gated branch)
Unchanged when `gate_mode == 0`. When GATED, **(v1.2-W3c, review M2) remaining accounts `drop_queue, market_0 …
market_4`** (the PDAs `["drops", arena]`, `["market", arena_id, k]`, each existing and this arena's; else
`BadDropQueue` 6114: without them a Completed match could never get its receipt and so never finalize). (**v1.2, P8:** requires `human_mask == 0`; humans play realtime arenas
only, and `join_lobby` is refused on a GATED arena, `GateBadArg`): as today, then for each agent slot tier GOOD, then
`set_league(w, agent_mask)` (the `rush-sim split-check --intents` set-up); `beat = 0`, `gate_reached = 1`,
`gate_tick = world.tick`, `cur_intents` = AUTO, `elig_mask = agent_mask & dir.alive` (v1.1), `live_mask = 0`,
`beat_deadline_slot = now + window_slots`. No timed task is scheduled (the bridge must not call `schedule_ticks`).
Emits `GatedStart`. Any number of agent seats ≥ 1 (bots fill the rest of the 12); the Arena default is 12 agent
seats (D-A1-1: targets 8, 5, 3, 1); the 4-seat minimum is the director service's lobby rule, not the program's.

### `start_final(slots: [u8; 3])` (existing instruction; gated branch, v1.1: `rounds: final_only`)
Unchanged when `gate_mode == 0` (the live Final after Classic rounds 1–3). When GATED: the short demo match that
starts at the Final. Same accounts and checks as the gated `start_sim` (authority, LOBBY, Match **Dealt**, ≥ 1 agent
seat), plus: the 3 slots distinct and < 12 (else `SlotNotAlive` / `InvalidChampion`). The World is the live
`start_final`'s rule: `director::start_final(vrf_seed, 12, roster_hash, alive = slots, elim = 0)`, i.e. the listed
slots alive and every other slot eliminated in round 3 (reason 0); roster as the gated `start_sim`. Then agent tiers +
`set_league(agent_mask)` and beat 0 open exactly as the gated `start_sim` (beats from the Final's intro). The Match is
mirrored as a full on-chain match (no `MATCH_FINAL_MODE`): slots, round 4, champion and `Completed` come from the
director. Emits `GatedStart`.

### `commit_intent(slot: u8, beat: u32, commit: [u8; 32])`
Signer: `InputBuf.owner` of `slot`. Accounts: `owner` (signer), `arena` (mut), `input` (mut), `session_token`
(required when `InputBuf.token` is set; must be that key and not expired).
Require: GATED + RUNNING; **`over == 0` (v1.2, P6; else `MatchOver`)**; `beat == Arena.beat`; `slot ∈ elig_mask`;
`now_slot < beat_deadline_slot`; no record for `beat` yet. Effect: record `{beat, commit, state 1}`,
`commit_mask |= bit`. Emits `IntentCommitted`.

### `reveal_intent(slot: u8, beat: u32, code: u8, arg: i8, salt: [u8; 16])`
Signer: any payer (the preimage is the authorisation). Accounts: `payer` (signer), `arena` (mut), `input` (mut).
Require: **`over == 0` (v1.2)**; `beat == Arena.beat`; record committed for `beat`, not revealed; reveal window open:
`commit_mask ⊇ elig_mask` **or** `now_slot ≥ beat_deadline_slot`; hash (§3) equals the record.
Effect: `code`, `arg` stored, `state 2`, `reveal_mask |= bit`. Validity is checked at `advance_beat` (G-3).
Emits `IntentRevealed`.

### `advance_beat(beat: u32)` — permissionless (G-1)
Accounts: `payer` (signer), `arena` (mut), `world`, then remaining: `map_0 … map_3`, `map_lobby`,
`input_0 … input_11` (read), **`drop_queue` (read; v1.2, P2: required, the PDA `["drops", arena]` whether or not it
exists; missing or another key → `BadDropQueue` 6114)**.
Require: GATED + RUNNING; **`over == 0` (v1.2)**; `beat == Arena.beat`; `gate_reached == 1` and `WorldAcc.part_pending == 0`;
director phase < DONE; and either `live ⊆ reveal_mask` or `now_slot ≥ beat_deadline_slot`, where
`live = agent_mask & dir.alive & {simulates}` if the round phase is RUSH, else 0.
Effect (World at the gate, decoded once):
- for each slot: `cur_intents[s]` = the revealed record of `beat` if `s ∈ live` and `intent_valid(w, s, i)`, else AUTO;
  `auto_mask` = live slots left AUTO;
- `mark_* = BeatMark::at(w, map)`; `live_mask = live`; `elig_mask = agent_mask & dir.alive` (the gate World's: the
  value the gate already wrote);
- **(v1.2 CP-07)** if the DropQueue exists and belongs to this arena + match: `drop_cut = min(drop_next, DropQueue.count)`
  then `drop_next = DropQueue.count` (a purchase is announced at the first advance after it and enters the World at
  the beat after that, telegraphed as before); else both unchanged (G-5). `BeatAdvanced.drop_cut` = the cut (layout
  frozen); read `drop_next` from offset 1467;
- `gate_reached = 0`; `beat += 1`; `commit_mask = reveal_mask = 0`; `beat_open_slot = now`;
  `beat_deadline_slot = now + window_slots` (extended at the gate, v1.2 P4, below).
Emits `BeatAdvanced`.

### `tick()` / `crank(budget)` (existing; gated behaviour)
Same accounts (+ the `drop_queue` at index 21). In GATED mode `arena` **and (v1.2, P3) `world`, `event_log`, `match`**
must be **writable**, and the EventLog must be **this arena's** (`EventLog.arena == arena`, i.e. the PDA
`["ev", arena]`), else no-op `BAD_ACCOUNTS` = 3, nothing written (a read-only Match or EventLog, another arena's log or
another account in its place would skip or misplace the phase-change mirror / events for good). The realtime tick
of the Arena build makes the same writability and EventLog checks (the live build does not have them: they are not
compiled there). harden #12: a `Match` with status Aborted never ticks: no-op **`NOT_RUNNING = 2`**, checked before
any gate logic (World bytes unchanged).
- At a tick start (`part_pending == 0`) with `gate_reached == 1`: no-op, code **`GATED = 5`**. World bytes and
  `WorldAcc.tick` are untouched (the usual no-op counters `executions` / `last_code` still move).
- A tick in progress (`part_pending ≠ 0`) always continues: gating happens only at tick boundaries.
- Every part: after `load_from`, `w.intents[s] = Intent::from_bytes(cur_intents[s])` for all 12 slots; intents are not
  written back.
- The real-time `NOT_DUE` gate is skipped (the beat gate paces the match) (G-6).
- Part 0 of the beat's first tick (`w.tick == mark_tick`): Chaos Drops ingested up to `drop_cut` only (G-5).
  **(v1.2, P1)** When `drop_cut` is ahead of the drops already in the World, the crank must bring this arena's
  DropQueue at index 21 (program-owned, this arena and match), else it is a no-op (`BAD_ACCOUNTS`; the World bytes,
  `tick` and `part_pending` are unchanged): no crank can skip a purchased drop. Simplest bridge rule: always pass
  the DropQueue PDA at index 21.
- A crank that sees the Match Aborted is a no-op `NOT_RUNNING` **and (v1.2, P6) sets `over = 2`**.
- After a **completed** tick: if `beat_boundary(w, map, mark)` **or the director reached DONE (v1.1)** →
  `gate_reached = 1`, `gate_tick = w.tick`, `elig_mask = agent_mask & dir.alive` (v1.1), **(v1.2, P4)
  `beat_deadline_slot = max(beat_deadline_slot, now + window_slots)`**, **(v1.2) `over = 1` at DONE**, emit
  `GateReached` (G-1). P4: the open beat's window never closes less than `window_slots` after its gate, however long
  the previous beat took to crank, so a long Skill beat still leaves the full window and a transaction bundling
  crank-to-gate + `advance_beat` cannot force the live seats to AUTO (the advance fails `DecisionOpen`). The
  `min_post_gate_slots` of the review is `window_slots` (no new config field). Read the deadline from the account:
  `BeatAdvanced.deadline_slot` is the value at advance (event layouts frozen).
  After DONE every crank is the `GATED` no-op and `advance_beat` fails `MatchOver`; the bridge calls `end_sim`.

## 5. Beat lifecycle (what the bridge does)

```
start_sim (GATED)                     beat 0 open, World paused at tick T0
  ├─ commit_intent × elig seats        (session key per seat)
  ├─ reveal_intent × committed seats   (when all elig committed, or after the deadline)
  └─ advance_beat(0)                   beat 0 runs; beat 1 opens (deadline = now + window)
crank(budget) … until gate_reached     meanwhile commit/reveal for beat 1 may proceed (AR-04 pipelining)
  └─ advance_beat(1) …
```
- Outside RUSH (lobby, intro, countdown, round end, intermission) `live = 0`: advance needs no reveals; the bridge just
  advances and cranks. The first RUSH beat of a round is decided at the gate where the phase became RUSH.
- The bridge commits for **every** seat in `elig_mask` (AUTO is a valid intent) so reveals open early; a seat that does
  not commit delays reveals to the deadline.
- Watchdog: after the deadline anyone may advance (missing = AUTO) and anyone may crank, so a stalled bridge cannot
  stop a match; no separate 30 s rule is needed.
- A reveal for a beat that was already advanced fails `WrongBeat`; that seat played AUTO (`auto_mask`).
- Session revoked or expired: `commit_intent` fails, so the seat plays AUTO (visible in `auto_mask`) (G-4).
- The crank's adaptive budget (`tools/keeper/crank.ts`) must treat `GATED` as "waiting", not "stuck".
- **Batching — the one rule (v1.2):** several instructions per transaction keep the same rules (they run in order).
  **5 `commit_intent` per transaction with a separate fee payer** (the bridge's; seats hold no SOL: 5 + payer fits,
  6 + payer is 1,318 B > 1,232 B; 6 only when the first seat pays its own fee); **up to 12 `reveal_intent` in one
  transaction** (any payer, 1,026 B); **`advance_beat` alone** (12 reveals + advance = 1,253 B; with the v1.2
  DropQueue account it is larger still). Per RUSH beat of 12 seats: 3 + 1 + 1 = **5 transactions** (v1.1 wrote 6 per
  tx / "4 tx", which needs a seat as fee payer).
- **Aborting a gated match (v1.2, P6):** send `abort_match` (the Match) **and** `abort_arena` **in one transaction**,
  so no decision instruction lands in between. `abort_arena` on a GATED arena sets **`over = 2`** itself (status
  ABORTED: commit / reveal / advance → `GateOff`, crank → `NOT_RUNNING`; the arena is free for `open_lobby`, which
  clears `over`). The bridge's `[abort_match, crank, abort_arena]` gives the same state (the crank, seeing the Match
  Aborted on a RUNNING arena, sets `over = 2` first: 38,735 CU, 935 B in `v12_abort_in_one_transaction`). If only
  `abort_match` landed, the next crank sets `over = 2` (commit / reveal / advance → `MatchOver`); until that crank or
  `abort_arena`, an `advance_beat` can still move the gate counters, but nothing ticks (harden #12). Then settle the markets (an Aborted match refunds every stake in full, the existing econ rule) and
  `finalize_match` (Aborted needs no receipt). No Crown. The bridge does all of it on a stuck verdict (A4 §4).

## 6. Determinism contract (gateway preview = chain)

The World after each beat equals this native replay with rush-core `VERSION = 3`:
1. `World::new(lobby)` → `director::start_match(vrf_seed, 12, roster_hash)` (roster: humans' wallets, everything
   else `bot:<slot>`), or for `final_only` (v1.1) `director::start_final(vrf_seed, 12, roster_hash, alive, elim = 0)`;
   agent slots `tier = GOOD`; `set_league(w, agent_mask)`.
2. Per beat: `w.intents = cur_intents` (from `BeatAdvanced`); `mark = BeatMark::at(w, map)`; then repeat
   `step_slice` (any budget; the result does not depend on it) with `needs_map` → `load_round` at tick starts, until a
   completed tick where `beat_boundary(w, map, mark)` **or `dir.phase ≥ DONE` (v1.1; the gateway's
   `run_beat_opts(stop_at_done = true)`)**. The World at the last gate is the World at DONE.
3. Chaos Drops (Final RUSH only, unchanged rule): purchases up to `drop_cut` enter at the beat's first tick with the
   usual telegraph (`drops::TELEGRAPH` = 23 ticks).
4. Compare `World::hash()` (or the raw bytes at `WorldAcc` offset 208, length at 132) after every gate. Mismatch = P0,
   the chain wins.

Clients must refuse a World whose `core_version` (WorldAcc 142, u16) is not 3. Today only Unity's
`OnChainSession` refuses (`CoreMatches`: 0 or equal low 16 bits); `packages/chain` reports it and does not refuse;
the gateway should refuse.

## 7. Errors (`ArenaError`, Anchor offset 6100; live codes 6000–6047 unchanged)

| Code | Name | When |
|---|---|---|
| 6100 | `GateOff` | arena not in GATED mode / not RUNNING |
| 6101 | `WrongBeat` | `beat != Arena.beat` |
| 6102 | `NotAgentSeat` | slot not in `agent_mask`, or seat already taken |
| 6103 | `SlotOut` | slot not in `elig_mask` |
| 6104 | `AlreadyCommitted` | second commit for the beat |
| 6105 | `CommitClosed` | commit at or after the deadline |
| 6106 | `NoCommit` | reveal without a commit for the beat |
| 6107 | `BadRevealHash` | hash mismatch (wrong salt / values / slot / beat) |
| 6108 | `RevealNotOpen` | reveal before every elig seat committed and before the deadline |
| 6109 | `AlreadyRevealed` | second reveal |
| 6110 | `GateNotReached` | advance while the previous beat is still running |
| 6111 | `DecisionOpen` | advance before the deadline with a live seat not revealed |
| 6112 | `MatchOver` | director DONE |
| 6113 | `GateBadArg` | `set_gate` / `join_agent` argument or state invalid; (v1.2) `join_lobby` on a GATED arena |
| 6114 | `BadDropQueue` | (v1.2) `advance_beat` without the DropQueue PDA in its place |
| 6115 | `BadClaim` | (v1.2-W3c) `claim_crown`: signature instruction, key, message, callsign or Match state wrong |
| 6116 | `AlreadyClaimed` | (v1.2-W3c) `claim_crown` after the Crown was claimed |

Session failures reuse the live `SessionInvalid` (6027) / `Unauthorized` (6000); the start reuses `SlotNotAlive`
(6006) / `InvalidChampion` (6011); join reuses `InvalidSlot` (6005), `AlreadyJoined` (6024), `BadArenaState` (6025).

## 8. Events (Anchor `emit!`, "Program data:" logs) — byte layout frozen (v1.1)

Each log line is `Program data: base64(disc ‖ payload)`, `disc = sha256("event:<Name>")[..8]`, payload Borsh
(little-endian, no padding). Decoded and checked against the account state in every LiteSVM gated match
(`tests/gated.rs` `play`).

| Event | Payload (offset: field) | Size | From |
|---|---|---|---|
| `GatedStart` | 0 arena · 32 match · 64 agent_mask u16 · 66 core_version u16 · 68 window_slots u32 · 72 deadline_slot u64 | 80 | gated `start_sim` / `start_final` |
| `IntentCommitted` | 0 arena · 32 beat u32 · 36 slot u8 · 37 commit [32] | 69 | `commit_intent` |
| `IntentRevealed` | 0 arena · 32 beat u32 · 36 slot u8 · 37 code u8 · 38 arg i8 | 39 | `reveal_intent` |
| `BeatAdvanced` | 0 arena · 32 beat u32 (now running) · 36 start_tick u32 · 40 deadline_slot u64 (of `beat + 1`) · 48 live_mask u16 · 50 auto_mask u16 · 52 intents [[u8; 2]; 12] · 76 drop_cut u8 | 77 | `advance_beat` |
| `GateReached` | 0 arena · 32 beat u32 (the beat that ended) · 36 tick u32 | 40 | `tick` / `crank` |
| `CrownClaimed` (v1.2-W3c) | 0 arena · 32 match · 64 asset · 96 slot u8 · 97 claimant | 129 | `claim_crown` |

The account state (§2) is authoritative; events are an indexing aid (a log can be truncated; read the account when in
doubt).

## 9. Decisions (accepted 2026-11-25)

- **G-1 Who ends a beat.** Draft: the program, with `beat_boundary` after each completed tick (no `ticks` argument).
  Alternative (doc 17 §5 / the brief): `advance_beat(beat, ticks)` with `1 ≤ ticks ≤ beat_max_ticks`. With a free
  `ticks` from a permissionless caller, anyone can front-run the bridge with another beat length (deterministic, but
  the preview diverges and beat timing becomes a lever). If you prefer `ticks`, I'd accept it only from the arena
  authority, and from anyone else only after the deadline, forced to `beat_max_ticks`.
- **G-2 Hash format** (§3) with `match` = the Match PDA. Your proposal; confirm.
- **G-3 Validity at advance, not at reveal.** With pipelining the World at reveal time can be mid-previous-beat;
  the gate World is the state the beat starts from.
- **G-4 Revoked session = AUTO while revoked**, not sticky for the rest of the match (a re-created token with the
  same seeds would work again). Sticky needs a per-seat flag set by someone; say if you want it.
- **G-5 Chaos Drops in gated mode:** ingest only at a beat's first tick up to `drop_cut` (else the tick a drop enters
  depends on when the buy lands between cranks, and the preview cannot match). Rule (Final RUSH only) unchanged.
- **G-6 Skip the real-time `NOT_DUE` gate in gated mode** (pauses make it meaningless; LiteSVM's frozen clock would
  block every tick after the first).
- **G-7 Tail layout + `vault` reserved now** (32 B of a fresh account, ≈ 0.0002 SOL rent); `_reserved` 64 B for W3c/W4b.

## 10. MagicBlock commits of the Arena build (doc 17 §8: ≤ 10 sponsored commits per delegated account)

**Gated mode commits nothing per beat**: `commit_intent`, `reveal_intent`, `advance_beat`, `tick` / `crank` and the
gated starts call no commit. Every commit site in the Arena build:

| Account | Lifetime | Instruction | Path | Per match | Cap status |
|---|---|---|---|---|---|
| `Match` | one match | `commit_round(round)` | sponsored | ≤ 4 (one per round, `Match.flags` bits 1–4) | safe |
| `Match` | one match | `finalize_match` / `finalize_match_action` | sponsored, commit + undelegate | 1 | safe (≤ 5 in total) |
| `Match` | one match | `complete_round` (Classic only; not used by gated matches) | sponsored | 0 | — |
| `Market` × 5, `DropQueue` | **per arena, long-lived** | `econ` `COMMIT_ECON` | **must be `a = 1`** (fee vault, paid by the delegated DropQueue PDA, `magic::commit_with_fee_vault`); `a = 0` stops after 10 | after settle (keeper) | W4: always `a = 1` + `topup` |
| `ChipBalance` | per wallet, long-lived | `econ` `CASHOUT` | sponsored (`magic::commit`) | per cash-out | **10 cash-outs per wallet, ever** (upstream, live too): request to core |
| `ArenaVault` (v1.2-W3c) | per arena | **never committed**: an undelegated Solana PDA with no data (only the Core owner); the record is the Match itself (§12) | — | 0 | safe |
| `Arena`, `WorldAcc`, `EventLog`, `InputBuf` × 12, sealed escrow / book | per arena | never committed | — | 0 | safe |

## 11. Throughput (LiteSVM, 1.4M CU per transaction; A3 §8)

Measured on the full gated matches of A3 §8.4 (12 agent seats, W2 schedules; `final_only` with random intents).
Crank budget ladder 6000 → 4500 → 2250 → 1000 (a crank that runs out of CU is resent one rung lower; the next
crank starts at 6000 again).

| match | ticks | beats (RUSH) | commit tx | reveal tx | advance tx | cranks landed (6000/4500/2250/1000) | CU-out resends (6000/4500/2250) | crank CU avg / max |
|---|---|---|---|---|---|---|---|---|
| W2 seed 2 | 4,684 | 110 (94) | 972 | 972 | 110 | 5,753 / 9 / 12 / 1 | 22 / 13 / 1 | 438,632 / 1,396,513 |
| W2 seed 3 | 10,082 | 182 (149) | 1,198 | 1,198 | 182 | 11,271 / 12 / 8 / 0 | 20 / 8 / 0 | 322,295 / 1,399,689 |
| W2 seed 4 | 8,742 | 168 (135) | 1,199 | 1,199 | 168 | 9,870 / 12 / 12 / 1 | 25 / 13 / 1 | 363,862 / 1,397,419 |
| final_only + drop | 1,662 | 31 (19) | 57 | 55 | 31 | 1,662 / 0 / 0 / 0 | 0 | 132,564 / 302,300 |

CU per instruction: `commit_intent` 7,530; `reveal_intent` 7,054; `advance_beat` 26–36k (avg 32–34k in 12-seat
League); gated no-op crank 10,833. Transaction sizes: commit 282 B, reveal 267 B, crank 874 B.

- **Cranks are about 95 % of all transactions.** A 12-agent League match is about 10–14k transactions unbatched
  (seed 3: 11,291 cranks + 2,396 commit/reveal + 182 advances, plus 28 resends).
- **Batched (§5: 6 commits per tx when the first seat pays the fee, 5 when a separate payer such as the keeper wallet signs too
  (6 + payer = 1,318 B > 1,232 B, measured on the local stack), 12 reveals per tx, advance alone):** commit/reveal drop to 3 tx per RUSH beat
  (seed 3: 2,396 → about 447), so a match is about 11.9k transactions.
- **Rate:** the longest match (10,082 ticks at 30 ticks/s ≈ 336 s of game time) needs about 34 crank tx/s plus
  ≤ 3 tx per beat for decisions. Doc 17 §6 measured 108 tx/s per sender, so **one sender keeps up**. W4
  recommendation: 2 senders (one cranks, one decisions + resends) for headroom and failover.
- **Ladder:** resends are rare (about 0.2–0.4 % of cranks); the 2250 and 1000 rungs land about once a match.
  Keep 6000 → 4500 → 2250 → 1000.
- **Open (A3 §8.5, core request):** some ticks need more than 1.4M CU in a single crank even at budget 1000,
  because one bot brain's route planning is not on the work meter. No crank can finish such a tick; the match
  stops there. 2 of 13 full League matches hit it (W2 seed 1 at tick 1,249; random seed 7 at 1,408). Until core fixes it, W4 should treat "every rung runs out of CU" as a stuck match (alert + abort per §5),
  not resend forever.

## 12. Settlement of an agent champion: Crown → ArenaVault, `claim_crown` (v1.2-W3c, review P9; built on `cp/e-settle`, ruling CP-02)

- **Receipt extension** in `Receipt._reserved` (288 B the live build never touches): `[0..2]` agent_mask u16 LE ·
  `[2]` xflags: VAULT 1, CLAIMED 2, **BOUND 4 (reserved, never set: a later owner-signed binding or registry)**,
  GATED 8 · `[3]` zero · `[4..36]` arena · `[36..228]` id16 × 12 (written by `join_agent`) · **`[228..288]` free,
  reserved, never written**.
- **GATED** is set by the gated start (`start_sim` / `start_final` on a GATED arena; `Match.flags` has no free bit:
  0 unranked, 1–4 rounds, 5 SIM_STARTED, 6 FINAL_MODE, 7 ECON). **Both finalize paths** (`finalize_match`,
  `finalize_match_action`) then refuse a *Completed* match without a WRITTEN receipt (`ReceiptNotReady`), so an agent
  Crown is always owed before the Match leaves the rollup. Consequence for the bridge: a gated arena needs its
  econ accounts (DropQueue + 5 Markets, `init_econ`) so `write_receipt` can run; without them a Completed gated match
  cannot finalize. An Aborted gated match needs no receipt.
- **Receipt rule:** `write_receipt` (econ op 10) on a GATED arena records agent_mask + arena. When the Match is
  Completed, the champion's slot is an agent seat, its claim key (`receipt.wallets[slot]`) is set **and its id16 is
  non-zero**, it sets **VAULT** and clears `NO_CROWN`; otherwise `NO_CROWN` stays (no stranded Crown).
- **Vault:** the PDA `["vault", arena]` of this program; never created, no data. It owns agent Crowns (Metaplex Core
  owner) and signs their transfer.
- **Mint:** item `what = 13` of `finalize_match_action`'s Magic Action and of the permissionless `econ` op 11
  (`mint_rewards`, the retry). 7 accounts like the human Crown: `match (w) · asset ["crown", match] (w) · vault ·
  treasury (w) · assets · Core · System`. The Magic Action pre-checks every condition (`still_owed`), so a vault
  Crown never makes the action fail (which could revert the undelegation it rides with). The human Crown and
  capsule paths are unchanged (`what = 0..12`).
- **Record:** the Match on Solana (never re-delegated: `delegate_match` needs Created; never closed): champion,
  `receipt.crown`, claim key, id16, CLAIMED. No ring, no extra account, nothing grows.
- **`claim_crown(callsign: [u8; 32])`** (Solana): accounts `claimant` (signer, w, pays the transfer), `match` (w),
  `asset` (w, = `receipt.crown`), `vault`, Core, System, instructions sysvar. The instruction right before it must be
  the Ed25519 precompile with **exactly one signature** whose signature, key and message all sit in that instruction
  (indexes `u16::MAX`), key = the claim key, message **exactly**:
  ```
  "fallrush-arena-claim-v1" (23 B) ‖ program id (32) ‖ cluster u8 (0 local build, 1 devnet build) ‖ arena (32)
  ‖ match (32) ‖ asset (32) ‖ claimant (32) ‖ len u8 ‖ callsign (len B)
  ```
  plus `id16(callsign) == receipt id16[champion]`. Then Core `TransferV1` (signed by the vault) moves the asset to the
  claimant; CLAIMED is set; `CrownClaimed` emitted. The message names the claimant (a copied transaction pays the same
  claimant), the asset and match (no replay elsewhere), program and cluster (no cross-deployment replay); CLAIMED and
  Core's owner check stop a second claim.
- **Magic Action CU:** the handler `mint_rewards_action([13])`, called in LiteSVM as the validator calls it (escrow
  PDA as signer, sigverify off), **102,442 CU** with a pre-funded Crown PDA to drain (22,879 CU when already minted:
  a no-op); `mint_rewards(13)` alone ≈ 80–82k. The action budgets 40,000 + 110,000 per item, plus **30,000 for item
  13** (180,000 for `[13]`). A gated match has no human seat (P8), so items 0–12 never ride with 13. Not verified:
  the Magic program's commit + undelegate itself and whether a failing post-undelegate action still leaves the Match
  undelegated (LiteSVM has no Magic program: devnet run); `still_owed(13)` pre-checks every condition so the action
  should not fail.
- **Pre-funded Crown PDA (review L4):** anyone can send lamports to `["crown", match]` before it exists, which would
  make Core's create fail. The vault path (item 13 and `mint_rewards(13)`) moves those lamports to the treasury first
  (the program signs for its PDA), so a pre-fund does not block it. The human Crown path (live code, unchanged for
  the byte-identity rule) still skips a pre-funded PDA in the action (`still_owed` = false) and its retry fails:
  a known live-build issue, reported, not fixed here.
- **Keeper / bridge retry:** for a receipt with xflag VAULT, retry `mint_rewards` with **what = 13, owner = the vault
  PDA**, never what = 0 to the claim key (`tools/keeper/econ.ts` `mintRewards`, arena build only).
- **Cluster byte:** 0 = the `localnet` build, 1 = every other build (devnet). A mainnet build (none exists; needs
  Akash's OK) must use **2** behind its own feature, so a devnet claim signature can never be replayed on mainnet.
- **Trust (disclose):** the claim key is bound by the arena authority at `join_agent` (from the agent's registration
  with the gateway). The binding is public on chain (`receipt.wallets[slot]` of every Match) but not signed by the
  agent: an operator could bind its own key. Whether to add an owner-signed binding (xflag BOUND, `[228..288]`) or a
  registry is Akash's decision; not built.
- **Aborted match:** no Crown; markets refund every stake (§5 abort procedure).

## 13. Known properties of the decision rule (P11; not bugs, tuning candidates)

- **Last revealer's option:** reveals open when every eligible seat has committed, and each reveal is public as it
  lands. The last seat to reveal sees every other intent of the beat first and may still reveal (its committed intent)
  or withhold (→ AUTO after the deadline). It cannot change its intent, only choose between it and AUTO.
- **A silent seat holds the beat:** one eligible seat that never commits keeps reveals closed until the deadline, and
  one live seat that never reveals keeps `advance_beat` closed until the deadline: every RUSH beat then lasts the full
  window after its gate (P4 makes that window start at the gate).
- **Proposed mitigation (not built; needs Akash's OK):** a short reveal window after the last commit (e.g. reveals
  open at `max(last commit, gate) `and close `reveal_slots` later; a seat that has not revealed by then is AUTO), and
  a shorter commit window than the full decision window, so a silent seat costs at most commit + reveal windows.

## 14. Bridge questions answered (v1.2 DRAFT, 2026-11-27)

1. **Crank budget and the gate World.** `crank(budget)` clamps the budget to `[SLICE_WORK, CRANK_MAX_WORK]` =
   `[1000, 6000]` (`sim::crank`) and `step_slice` gives the same World for any budget sequence (§6: the result does
   not depend on it). So `budget − (nonce % 32)` for unique signatures is fine: values below 1000 are **accepted and
   run as 1000** (the instruction data still differs, so the signature is unique), values above 6000 run as 6000.
   Test: `v12_gate_world_independent_of_crank_budgets` (keeper ladder vs bridge-style budgets incl. < 1000: equal
   World bytes and `gate_tick` at every gate of a `final_only` match). `tick()` (no argument) is the realtime
   instruction: do not use it in gated mode.
2. **Match / Receipt layout:** unchanged in v1.2-P (no Match field added or moved): `status` at account offset 26,
   `vrf_seed` 170, `champion_slot` 294 (as `tests/gated.rs`). The v1.2-W3c sketch writes only inside
   `Receipt._reserved` (no offset moves either).
3. **`end_sim` after `over = 1`:** still required. `over = 1` only closes commit / reveal / advance; the arena stays
   RUNNING (cranks are `GATED` no-ops) until `end_sim` sets it DONE (`end_sim` needs World phase ≥ DONE), and
   `open_lobby` refuses a RUNNING arena.
4. **`finalize_match` on an Aborted gated Match before its markets are settled:** the program allows it (only a
   *Completed* match with markets needs the receipt). **Do not:** `settle` reads the Match, and after finalize it is
   undelegated (back on Solana), so settling afterwards depends on the rollup reading a non-delegated account
   (not tested here). Bridge rule: abort (one tx, §5) → settle all 5 markets (Aborted = every stake refunded) →
   `finalize_match`.
5. **`join_agent` in v1.2-W3c (built on `cp/e-settle`):** `join_agent(slot: u8, wallet: Pubkey, callsign:
   [u8; 32])` (data: discriminator ‖ slot ‖ wallet 32 B ‖ callsign 32 B), accounts in order: `authority` (signer),
   `arena` (mut), `input` (mut), `seat`, `session_token` (optional: the program id for none), **`match_account`
   (mut, last)**. `wallet ≠ 0` needs a non-zero callsign (else `GateBadArg`). In v1.2-P it stays `join_agent(slot,
   wallet)` with the first five accounts.

### CP-07 (v1.2, decided 2026-11-27; markets.md §10.1 / §10.2 with the lead's corrections)
- **Champion lock on a GATED arena:** a Champion bet (plain or sealed commit) is refused `MarketClosed` while the
  World is in RUSH **or the open beat has any reveal** (`reveal_mask ≠ 0`). The reveal clause is belt-and-braces: a
  beat whose gate World is not in RUSH (e.g. COUNTDOWN) is all AUTO (`advance_beat` applies intents only to `live`
  seats, which needs round phase RUSH), so its reveals carry no information that acts on the game; the lock only keeps
  a bettor from reading revealed intents before betting. The lock does **not** apply to the permissionless sealed-escrow
  close (`p6` CLOSE keys on the Champion market's own window; review M-A). Arena build only (`FinalView.gated_lock` under `cfg(arena)` on existing lines;
  the live `.so` is byte-identical).
- **One-beat drop lag:** `drop_next` (1467), rule above.
- **Drop cut-off:** `buy_drop` on a GATED arena is refused `DropClosed` once `over ≠ 0` (no advance can follow, so the
  drop could never land). Measured: in a `final_only` match **advances always follow the last RUSH beat** (9 more
  gates through round result to DONE), so a drop announced at the last RUSH advance is cut at the next one and enters
  the World **after** RUSH (no game effect). The end of the Final is not known at purchase time (it ends when one
  finalist is left), so a purchase in the Final's last RUSH beat (or two) can still be lost: a refund rule is
  markets.md §10.3 (Akash's call).
- **Finalize (question from F):** on the W3c build a *Completed* gated match needs a WRITTEN receipt to finalize on
  both paths, with or without `MATCH_ECON`; `write_receipt` needs the DropQueue + 5 Markets to exist, which the gated
  start now requires (review M2), so every gated match that starts can get its receipt. A bridge that finalizes
  without `write_receipt` fails `ReceiptNotReady`; an Aborted gated match needs no receipt.

## Changelog
- v0 (2026-11-25): draft.
- v1 (2026-11-25): frozen; G-1…G-7 accepted as drafted (G-1: the program ends beats with `beat_boundary`; no `ticks` argument).
- v1.1 (2026-11-26): rebased on `arena` (harden #12: aborted matches never tick in gated mode too, round_phase
  refreshed at the gated starts, Completed sticky; layouts unchanged); `elig_mask` = agent & alive of the gate World
  (refreshed at the gate; W2 note 1); a beat also ends at DONE (W2 note 2); gated `start_final` = `final_only` (W2
  Q3); event byte layouts frozen (§8); commit list (§10); batching allowed, measured (§5, §11); abort procedure (§5);
  program ID and IDL (§1). No account offset, instruction argument, error code or event field changed: a v1 client
  keeps working (W2's driver already accepts both v1.1 behaviours: `driver_survives_either_w3_fix`).
- v1.1 addendum (2026-11-27): throughput measured (§11); the committed IDL lists the gated errors 6100–6113 (names
  and codes as in §4); open item: a tick can need more than one transaction's CU (rush-core, A3 §8.5), so W4 must
  treat "every crank rung runs out of CU" as a stuck match. No layout, argument, code or event change.

**v1.1 addendum (2026-11-27, R4 local stack):** no layout change. Batching note above (5 commits per tx with a
separate fee payer). On the local MagicBlock stack (50 ms slots) a beat's decisions with the 10 s default window take
≈ 1 s when every seat reveals; a sequential driver cannot meet a 1 s window (commits arrive after the deadline →
`CommitClosed` 6105 → AUTO, which is the rule working, not a fault).
- **v1.2 DRAFT (2026-11-27, `cp/b-program`; started on `arena-p2`):** review fixes (v1.2-P) and the W3c sketch.
  - P1: a crank at the beat's first tick with `drop_cut` ahead of the World's drops needs the DropQueue (else no-op).
  - P2: `advance_beat` requires the DropQueue PDA (`BadDropQueue` 6114).
  - P3: the crank needs World / EventLog / Match writable and the arena's own EventLog (gated and, in the Arena build,
    realtime; the EventLog identity check added after review M1).
  - P4: `beat_deadline_slot = max(deadline, now + window_slots)` at the gate.
  - P5: `join_agent` zeroes the seat's ring.
  - P6: `over` (account offset 1560): `MatchOver` for commit / reveal / advance after DONE or after a crank saw the
    Match Aborted; abort procedure rewritten (§5).
  - P7: `set_gate(REALTIME)` refused while agents are seated. P8: no human in a GATED arena (`join_lobby`,
    `set_gate(GATED)`, gated starts).
  - Review M2 / L4 (W3c): the gated start needs `drop_queue, market_0 … market_4` as remaining accounts (6114); a
    pre-funded Crown PDA is drained, not a blocker.
  - P9 / W3c (built on `cp/e-settle`, ruling CP-02; not in `cp/b-program`): `join_agent(slot, wallet, callsign)` +
    the Match account (last); a wallet needs a callsign; receipt extension (xflags VAULT / CLAIMED / BOUND reserved /
    GATED, `[228..288]` free); VAULT only with an id16; finalize of a Completed gated match needs the receipt; vault
    Crown item 13 (+30k CU); `claim_crown`; errors 6115 `BadClaim`, 6116 `AlreadyClaimed`; event `CrownClaimed` (§12).
  - P11 documented (§13). Batching rule unified (§5: 5 commits per tx with a separate payer, reveals ≤ 12, advance
    alone).
  - Unchanged: every v1.1 account offset, event layout and error code; the live build (required byte-identical to the
    pre-Arena tree: `scripts/p2-identity.sh`, result in A3 §12).
