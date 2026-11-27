# Interface: `fall_rush` gated mode (Arena W3)

**Version:** v1.1 **FROZEN** · 2026-11-26 · branch `arena-w3` (rebased on `arena` `3638c6b`: Fall Rush sync 1 + W1
decisions). v1 frozen 2026-11-25. What changed: changelog at the end; every v1.1 rule is marked **(v1.1)**.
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
| IDL | `programs/target/idl/fall_rush.json` | **`docs/arena/interfaces/fall_rush_arena.json`** (committed; `bash scripts/w3-idl.sh`: `anchor idl build -p fall_rush -- --features arena`, plus the gated errors 6100–6113, which Anchor's one-error-enum IDL builder leaves out) |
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
| 1467 | `_pad0` | u8 | |
| 1468 | `cur_intents` | [[u8; 2]; 12] | the running beat's intents per slot (`Intent::to_bytes`: code, arg as u8); AUTO = `[0, 0xFF]` |
| 1492 | `mark_tick` | u32 LE | `BeatMark` of the running beat (taken at the gate) |
| 1496 | `mark_wave` | i32 LE | |
| 1500 | `mark_phase` | u8 | |
| 1501 | `mark_floor` | [u8; 12] | |
| 1513 | `_pad1` | [u8; 7] | |
| 1520 | `beat_open_slot` | u64 LE | slot of the last advance (latency measurement) |
| 1528 | `vault` | Pubkey | reserved for W3c (ArenaVault PDA); zero until then |
| 1560 | `_reserved` | [u8; 64] | zero |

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

A record counts for beat `b` only when `rec.beat == b && state ≥ 1`. `open_lobby` zeroes the ring.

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

### `join_agent(slot: u8, wallet: Pubkey)`
Signer: arena authority. Accounts: `authority` (signer), `arena` (mut), `input` (mut, `Arena.inputs[slot]`),
`seat` (the seat key; not a signer), `session_token` (optional `SessionTokenV2`).
Arena in LOBBY and GATED; slot free (`human_mask | agent_mask` bit clear); seat key not already an owner.
With a token: the join_lobby checks (target program, `session_signer == seat`, `authority == wallet`, seeds, not
expired). Effect: `InputBuf.owner = seat`, `.token = token or default`, `Arena.owners[slot] = seat`,
`agent_mask |= 1 << slot`. `wallets[]` / `human_mask` untouched: in the World an agent seat is a bot seat
(roster entry `bot:<slot>`).

### `start_sim()` (existing instruction; gated branch)
Unchanged when `gate_mode == 0`. When GATED: as today, then for each agent slot tier GOOD, then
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
Require: GATED + RUNNING; `beat == Arena.beat`; `slot ∈ elig_mask`; `now_slot < beat_deadline_slot`; no record for
`beat` yet. Effect: record `{beat, commit, state 1}`, `commit_mask |= bit`. Emits `IntentCommitted`.

### `reveal_intent(slot: u8, beat: u32, code: u8, arg: i8, salt: [u8; 16])`
Signer: any payer (the preimage is the authorisation). Accounts: `payer` (signer), `arena` (mut), `input` (mut).
Require: `beat == Arena.beat`; record committed for `beat`, not revealed; reveal window open:
`commit_mask ⊇ elig_mask` **or** `now_slot ≥ beat_deadline_slot`; hash (§3) equals the record.
Effect: `code`, `arg` stored, `state 2`, `reveal_mask |= bit`. Validity is checked at `advance_beat` (G-3).
Emits `IntentRevealed`.

### `advance_beat(beat: u32)` — permissionless (G-1)
Accounts: `payer` (signer), `arena` (mut), `world`, then remaining: `map_0 … map_3`, `map_lobby`,
`input_0 … input_11` (read), optional `drop_queue` (read).
Require: GATED + RUNNING; `beat == Arena.beat`; `gate_reached == 1` and `WorldAcc.part_pending == 0`;
director phase < DONE; and either `live ⊆ reveal_mask` or `now_slot ≥ beat_deadline_slot`, where
`live = agent_mask & dir.alive & {simulates}` if the round phase is RUSH, else 0.
Effect (World at the gate, decoded once):
- for each slot: `cur_intents[s]` = the revealed record of `beat` if `s ∈ live` and `intent_valid(w, s, i)`, else AUTO;
  `auto_mask` = live slots left AUTO;
- `mark_* = BeatMark::at(w, map)`; `live_mask = live`; `elig_mask = agent_mask & dir.alive` (the gate World's: the
  value the gate already wrote);
- `drop_cut = DropQueue.count` (if passed and it belongs to this arena + match, else unchanged) (G-5);
- `gate_reached = 0`; `beat += 1`; `commit_mask = reveal_mask = 0`; `beat_open_slot = now`;
  `beat_deadline_slot = now + window_slots`.
Emits `BeatAdvanced`.

### `tick()` / `crank(budget)` (existing; gated behaviour)
Same accounts (+ the optional `drop_queue` at index 21). In GATED mode `arena` must be **writable** (else no-op
`BAD_ACCOUNTS`). harden #12: a `Match` with status Aborted never ticks: no-op **`NOT_RUNNING = 2`**, checked before
any gate logic (World bytes unchanged).
- At a tick start (`part_pending == 0`) with `gate_reached == 1`: no-op, code **`GATED = 5`**. World bytes and
  `WorldAcc.tick` are untouched (the usual no-op counters `executions` / `last_code` still move).
- A tick in progress (`part_pending ≠ 0`) always continues: gating happens only at tick boundaries.
- Every part: after `load_from`, `w.intents[s] = Intent::from_bytes(cur_intents[s])` for all 12 slots; intents are not
  written back.
- The real-time `NOT_DUE` gate is skipped (the beat gate paces the match) (G-6).
- Part 0 of the beat's first tick (`w.tick == mark_tick`): Chaos Drops ingested up to `drop_cut` only (G-5).
- After a **completed** tick: if `beat_boundary(w, map, mark)` **or the director reached DONE (v1.1)** →
  `gate_reached = 1`, `gate_tick = w.tick`, `elig_mask = agent_mask & dir.alive` (v1.1), emit `GateReached` (G-1).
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
- **Batching (v1.1, no semantic change):** several instructions per transaction are allowed and keep the same rules
  (they run in order). Measured (§11): `commit_intent` × 6 per transaction (6 seat signatures, 1,182 B), all 12
  `reveal_intent` in one transaction (1,026 B, any payer), `advance_beat` alone (12 reveals + advance = 1,253 B, over
  the 1,232 B limit). Per RUSH beat of 12 seats: 2 + 1 + 1 = **4 transactions instead of 25**.
- **Aborting a gated match:** `abort_match` (the Match) **and** `abort_arena` (the arena). `abort_match` alone already
  freezes the World (cranks = `NOT_RUNNING`), but only `abort_arena` closes `commit` / `reveal` / `advance`
  (`GateOff`), because `advance_beat` has no `Match` account.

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
| 6113 | `GateBadArg` | `set_gate` / `join_agent` argument or state invalid |

Session failures reuse the live `SessionInvalid` / `Unauthorized`.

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
| `ArenaVault` (W3c) | per arena, long-lived | not built yet | must use the fee-vault path | — | W3c / W4 |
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
