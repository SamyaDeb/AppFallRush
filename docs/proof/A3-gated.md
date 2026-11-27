# A3: `fall_rush` gated mode (Arena W3), 2026-11-25

Interface: `docs/arena/interfaces/program-gated.md` v1 (frozen, `c8c0c2c`). Branch `arena-w3`, worktree
`~/Downloads/fall-rush-arena-w3` (its own checkout: the W2 session works in `~/Downloads/fall-rush-arena`).
Local and LiteSVM only. Nothing deployed; the live program `4yehff…Dsk4`, arenas 2/3, keepers and fallrush.fun untouched.

## 1. Program ID and build

- Arena program ID **`7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`**. Keypair generated with `solana-keygen new
  --silent` (seed phrase never printed) into `programs/target/deploy/fall_rush_arena-keypair.json` (gitignored:
  `**/target/`, `*keypair*.json`), mode 600; backup outside the repo at `~/.config/fall-rush/arena/` (a worktree
  removal deletes `target/`).
- One crate, two builds: `declare_id!` under `#[cfg(not(feature = "arena"))]` / `#[cfg(feature = "arena")]`. Anchor
  1.0.2 carries `#[cfg]` on instruction handlers through dispatch, accounts and CPI codegen (`anchor-syn`
  `parser/program/instructions.rs` `parse_cfg`), so no thin crate (which would put `#[program]` inside a dependency:
  IDL generation and the exported entrypoint get fragile). `Anchor.toml` unchanged (it names the live program);
  never run `anchor keys sync` (it rewrites `declare_id!`).
- Build: `scripts/w3-sbf.sh` (under this repo's `scripts/heavy-lock.sh`): feature off → `deploy/fall_rush.so`,
  `--features arena` → `deploy/fall_rush_arena.so`.

## 2. The live build stays the same program

Baseline: the feature-off build of `c8c0c2c` (= `b7ea7a0` code), built in the same worktree path before any W3 edit:
sha256 `baa558606b86380f4eb182cfd58a399477c6d412d0154e511648550888ae079c`, 1,230,408 B.

The W3 feature-off build is **not byte-identical** (sha256 `cbea2565…`, same size): rustc embeds source line numbers
in panic locations, and the `#[cfg(feature = "arena")]` lines shift them. `scripts/w3-identity.py` proves it is the
same program:

| Section | Result |
|---|---|
| `.rodata` | identical |
| `.data.rel.ro` | 46 words differ, every one a `core::panic::Location.line` (8 bytes after an unchanged file-name length; e.g. sim.rs 261 → 271 = the 10 inserted lines) |
| `.text` | 134,567 instructions, 72 differ, every one `stw [r10 - off], imm` with only the line immediate changed |

The checker rejects a real change (baseline vs the arena build: DIFFERENT). It runs in every `w3-sbf.sh`.

## 3. W3a: gated skeleton (`programs/fall_rush/src/gate.rs`, hooks in `lib.rs` / `sim.rs`)

- **Accounts:** gate state in tails (interface §2): `Arena` 1,432 → 1,624 B (`ArenaGate` 192 B at 1432), `InputBuf`
  248 → 568 B (8 × 40 B `IntentRec` at 248). `init_arena` / `init_input` use `sim::ARENA_SPACE` / `INPUT_SPACE`
  (= today's sizes when the feature is off). Accounts of the new program are created at full size before delegation,
  so the realloc question does not arise; existing struct layouts and all client offsets are unchanged.
- **Instructions (arena build):** `set_gate`, `join_agent`; `start_sim` branches to `gate::start_sim_gated` when the
  arena is GATED (same checks, `sim::start_sim`, then agent seats tier GOOD + `set_league(agent_mask)`, beat 0 open,
  World paused); `tick` / `crank` branch (in `sim::tick_with`) to `gate::tick_gated`, a copy of the realtime tick body
  with the gated rules (no-op at the gate, intents from the tail, no real-time gate, drops at the beat's first tick up
  to `drop_cut`, `beat_boundary` after each completed tick). The realtime tick body is untouched.
- **Guards (arena build):** `join_lobby` refuses an agent seat; `start_final` and `schedule_ticks` refuse a GATED
  arena; `open_lobby` clears the per-match gate state (mode, window, vault kept) and the intent rings.
- `WorldAcc.core_version` = 3 (written by the existing `stamp_match`).

## 4. Tests

| Suite | Build | Result |
|---|---|---|
| `gated` (W3a): account sizes + core version; gated start pauses the World at beat 0 (gate fields, tier GOOD + `sf::AGENT` on agent seats, League targets, gated crank no-op: World bytes and tick unchanged, code 5; read-only arena = BAD_ACCOUNTS no-op); realtime mode in the arena build still ticks; seat rules (join_agent needs GATED, bad mode, double seat / key, human on an agent seat → SlotTaken, set_gate refused while running) | arena | **4/4** (`docs/proof/a3/sbf-w3a.txt`) |
| `econ` (5) + `p6` (3), unchanged tests | feature off | **8/8** |
| same, `W3_ARENA=1` (arena build, realtime mode) | arena | **8/8** (`docs/proof/a3/sbf-w3a-existing.txt`) |

Fixtures `tests/fixtures/{mpl_core,session_keys}.so` copied from the local FallRush-fullchain / -p6 worktrees
(earlier devnet dumps; sha256 `7e033fd2…`, `bc220991…`, identical across copies); not downloaded again.
Not run yet: the TS `programs/tests/lifecycle.ts` (needs a local validator / mb-stack).

## 5. W3b: commit / reveal / advance

`commit_intent` (seat key; + its session token when set), `reveal_intent` (any payer; the preimage authorises),
`advance_beat` (permissionless; the World at the gate decoded once). As interface v1 §4, with G-1 (the program ends
beats), G-3 (validity at advance against the gate World), G-5 (`drop_cut`). Events `IntentCommitted`,
`IntentRevealed`, `BeatAdvanced`, `GateReached`, `GatedStart`.

### 5.1 Tests (`crates/rush-core-sbf-check/tests/gated.rs`, `docs/proof/a3/sbf-w3b.txt`): 8/8

| Test | Checks |
|---|---|
| `commit_reveal_advance_rules` | wrong beat → 6101; another seat's key → refused; non-agent slot → 6102; happy path commit → reveal → advance (applied intents, live / auto masks, `beat + 1`, `gate_reached = 0`, `BeatAdvanced` logged); **double commit → 6104**; **reveal before every eligible seat committed (before the deadline) → 6108**; **advance before the deadline with a missing reveal → 6111** (with no reveal and with one of two); **wrong salt / wrong values / a rival's preimage on another slot → 6107**; double reveal → 6109; advance while the beat runs → 6110; **late reveal: commits without reveals, deadline passed, advance → both seats AUTO, the reveal afterwards → 6101**; commit after the deadline → 6105 |
| `a_gated_tick_beyond_the_gate_is_a_no_op_and_beats_end_by_the_program` | 6 beats: each ends at a completed tick within `beat_max_ticks`, `gate_tick` = World tick; cranks at the gate (6000, 1000) leave the World bytes unchanged, code 5. (G-1 replaces the brief's "`ticks` above `beat_max_ticks` rejected": there is no `ticks` argument.) |
| `full_gated_league_match_parity` | below |
| `session_seat_revoked_plays_auto` | `join_agent` with a `SessionTokenV2` (a token of another signer refused); commit needs the token account (without it → refused); after the token is **revoked** (closed) the seat's commit fails and at the next advance it plays **AUTO** (`auto_mask` bit set) while the other seat's revealed intent applies; an **expired** token is refused the same way (G-4: AUTO while revoked, not sticky) |
| W3a tests (4) | as §4 |
| `econ` (5) + `p6` (3) on the W3b builds | feature off 8/8, arena realtime 8/8 (`docs/proof/a3/sbf-w3b-existing.txt`) |

### 5.2 Parity: full gated League matches vs a native replay

6 agent seats + 6 bots, all 4 rounds through the director (lobby → Capsule Run → Goo Tower → Star Fountain → Lid
Flip). Each RUSH beat: every eligible seat commits a random intent drawn from the gate World
(`intent::random_intent`, ~20 % AUTO, some invalid on purpose), one seat in eight withholds its reveal (the test then
passes the deadline: that seat must play AUTO). Non-RUSH beats advance with no decisions. The chain is cranked with the
keeper's adaptive budget (6000 → 4500 → 2250 → 1000 on a CU failure). The native side starts from `World::new` +
`director::start_match` + tier GOOD + `set_league`, applies the intents it validates itself (`intent_valid` on its own
gate World) and steps `step_slice(1000)` until `beat_boundary`. Asserted at **every gate**: chain World bytes ==
native World bytes, and the chain's applied intents and live / AUTO masks == the native ones.

| Seed | Beats (RUSH) | Ticks | Intents applied | AUTO (missing / invalid) | Champion | Tx | Result |
|---|---|---|---|---|---|---|---|
| 7 | 172 (139) | 11,365 | 437 | 8 | slot 2 (agent) | 14,168 | **equal at every gate** |
| 11 | 138 (105) | 9,861 | 376 | 9 | slot 5 (agent) | 12,339 | **equal at every gate** |
| 23 | 134 (101) | 9,362 | 337 | 9 | slot 3 (agent) | 11,553 | **equal at every gate** |

The gated `start_sim` World equals the native start (asserted before beat 0).

### 5.3 CU (LiteSVM, 1.4M CU per transaction, worst over the 3 matches)

| Instruction | CU max |
|---|---|
| `commit_intent` | 7,530 |
| `reveal_intent` | 7,054 |
| `advance_beat` (World decode, 12 intents validated, `BeatMark`) | 35,150 |
| gated `crank` at the gate (no-op) | 10,764 |
| gated `crank(6000)`, landed | 1,399,877 |
| gated `crank(4500)`, landed | 1,390,097 |
| gated `crank(2250)`, landed | 1,386,444 |
| gated `crank(1000)`, landed | 1,305,006 |

**The 1.4M bar holds for every landed crank, but not for every attempt at budget 6000:** 18 / 38 / 41 crank
transactions per match (of ~10–12k) ran out of CU at 6000 (or 4500) and were re-sent at the next budget, as
`tools/keeper/crank.ts` already does in the live fullchain flow (its note: "6000 → 1.43M (rare)"). The slice size
does not change the result (parity above uses 1000 natively against the chain's mix). The bridge must keep that
fallback. Commit / reveal / advance are far under any limit (≈ 19 small transactions per RUSH beat for 6 seats).

### 5.4 Not yet verified
- The local MagicBlock stack (delegated accounts, ER slot clock, real event logs) and devnet.
- Chaos Drops in gated mode (`drop_cut`): no Final RUSH drop purchase in the parity runs.
- `BeatAdvanced` payload decoding (only presence of the log is asserted).

## 6. CU (W3a, kept)

| Instruction | CU |
|---|---|
| realtime `crank(6000)` in the arena build (lobby tick) | 161,565 |

## 7. Devnet plan (proposal; nothing runs without Akash's OK)

**Before devnet (local, no OK needed):**
1. Arena IDL: `anchor idl build -p fall_rush -o programs/target/idl/fall_rush_arena.json -- --features arena`
   ([CHECK] that `idl build` passes the feature through; else `cargo test --features arena,idl-build
   __anchor_private_print_idl`).
2. `tools/keeper/lib.ts`: program switch by env (`FR_PROGRAM=arena` → id `7KUt…gwv4` + `fall_rush_arena.json`;
   default = today). Shared with W4; live default unchanged.
3. A small gated driver `tools/arena-w3/run-gated.ts` (create → delegate → deal → open_lobby → set_gate →
   join_agent ×6 → start_sim → per beat commit / reveal / advance + adaptive crank → end_sim → finalize), random
   intents, writes each gate's World bytes for an offline native replay (the §5.2 check, from chain data).
4. Run it on the **local MagicBlock stack** (`scripts/p2-local.sh` pattern, under heavy-lock): 3 full gated matches,
   replay equal at every gate; measure the local slot time.

**Devnet (needs OK):**

| Step | Command / action | Cost (devnet SOL) |
|---|---|---|
| Deploy | `solana program deploy programs/target/deploy/fall_rush_arena.so --program-id programs/target/deploy/fall_rush_arena-keypair.json --max-len 1500000 -u devnet -k <deployer>` | program data ≈ **10.44** locked (1.5 MB max-len, room for W3c); the buffer (≈ 9.15 for 1,313,896 B) is refunded after the deploy, so ≈ **19.6 needed at the peak** |
| Config | `initialize_config` (upgrade authority = deployer; game authority = the bridge wallet) | ≈ 0.002 |
| Arena | `init_arena(id 1)`, 12 × `init_input`, 5 map blobs uploaded + sealed (`tools/keeper/setup.ts` with the switch), `set_arena(slot_ms = measured)` | maps ≈ 0.99, arena / world / event log / inputs ≈ 0.13 |
| Delegate | `delegate_sim` kinds 0–3 to devnet-as | ≈ 0.05 (delegation records) |
| Matches | `create_match` + `request_deal` per match, then the gated driver on the ER (rollup transactions are free) | ≈ 0.01 per match |
| Measure | devnet-as slot time before `set_gate` (P0 measured 10.0 ms; window 10 s = 1,000 slots at that rate) | 0 |

Gate: 3/3 gated League matches settle on devnet-as, chain World = native replay at every gate, crank CU ≤ 1.4M per
landed transaction, wall time per match recorded. The live program, arenas 2 / 3, keepers and fallrush.fun are not
touched (different program id and PDAs). Rollback: `solana program close` reclaims the ≈ 10.4 SOL.

**Questions for the OK:** which deployer / upgrade-authority wallet (path, not the key); which wallet is the arena's game
authority (the W4 bridge's); confirm the ~20 SOL peak is available.

## 8. Phase 1 (doc 18 R1 + R2), 2026-11-26

### 8.1 R1: rebase on `arena` and the semantic review of the harden merge

`arena-w3` rebased onto `arena` `3638c6b` (Fall Rush sync 1 `a003f3b` + W1 decisions `f2b9f68` + plan docs): one
textual conflict (`docs/arena/STATUS.md`, both sides kept); `programs/fall_rush/src/sim.rs` merged cleanly. Review
of every harden #12 change against gated mode:

| Upstream change | Gated mode before the fix | Now |
|---|---|---|
| `tick_inner`: an aborted `Match` never ticks (`match_aborted`, `NOT_RUNNING`) | **gap**: `tick_with` sends a gated arena to `gate::tick_gated` before `tick_inner`, and `tick_inner_gated` is a copy made before harden, so a gated crank kept stepping an aborted match | the same check in `tick_inner_gated`, right after the account checks and **before** the gate logic (`sim::match_aborted` made `pub(crate)`); test `aborted_gated_match_never_ticks` (mid-beat and at a gate: `NOT_RUNNING`, World bytes, tick and part unchanged, Match stays Aborted) |
| `start_sim` / `start_final`: `wa.round_phase = w.round.phase` | holds: the gated start calls `sim::start_sim`; `start_gated` changes tiers / League only, not `round.phase` | asserted in every gated match (`play`: a stale `round_phase` 0xEE written before the start is refreshed), also for the gated `start_final` (which writes it itself) |
| `mirror_match`: Aborted untouched, Completed sticky | holds: the gated tick calls `sim::mirror_match` | asserted at DONE in every gated match (Completed, champion, placement 1, the last round played: 4, or 2 when a League ends early as W2 seed 2 does) and again after more cranks and `end_sim` |
| `submit_input` skips consumed ticks | agent seats never use it | human seats: the upstream `harden`, `econ`, `p6` suites pass on the arena build (`W3_ARENA=1`, §8.4) |
| Qualify early-end refunds, `bet_window` ≥ 2 alive | econ, unchanged by W3 | `econ` suite on both builds |
| `magic::commit_with_fee_vault`, `COMMIT_ECON a = 1` | gated mode commits nothing | commit list in interface §10 |

`advance_beat` has no `Match` account, so it cannot see an aborted match: the World stays frozen (cranks no-op) but the
gate counters could still move. Decision: no account-list change (it would break v1); the bridge pairs `abort_match`
with `abort_arena`, which closes commit / reveal / advance (`GateOff`, tested). Interface §5.

### 8.2 The live-build identity check, new baseline

Baseline = the feature-off build of `arena` `3638c6b` (the tree before the W3 rebase: harden fixes + W1's rush-core,
so **not** FallRush's deployed `.so`; A1 §8), built by `scripts/w3-baseline.sh` **in this worktree** (panic
`Location`s embed source paths, so a scratch worktree at another path would differ in `.rodata` for path reasons
only): sha256 `8b9b78cb14b66b16d27294873fba69cd981f0b9dacaf6413e66e5873e6954e27`, 1,255,376 B. (The old `c8c0c2c`
baseline is kept as `programs/target/baseline/fall_rush-c8c0c2c.so`.)

| Build | sha256 | Size | `w3-identity.py` vs baseline |
|---|---|---|---|
| W3 feature off (Phase 1 tree) | `c18423f5…2416` | 1,255,376 | **SAME PROGRAM**: `.rodata` identical; `.data.rel.ro` 46 words differ, all `Location.line`; `.text` 137,457 lines, 72 differ, all line-number stores |
| W3 arena (`--features arena`) | `adc98a74…8aaf48` | 1,343,704 | DIFFERENT PROGRAM (the checker rejects a real change) |

After the `ArenaError` IDL change (§8.6), the arena build is `10213135…c4f65e` (1,343,704 B); against `adc98a74…`
`w3-identity.py` reports SAME PROGRAM (only panic line numbers moved). The feature-off build is unchanged
(`c18423f5…2416`, SAME PROGRAM vs the baseline), report `docs/proof/a3/sbf-w3.txt`.

### 8.3 v1.1 decisions (each with the options considered)

| Question | Options | Taken | Why |
|---|---|---|---|
| `elig_mask` staleness (W2 note 1) | (a) keep `agent_mask` from the start; (b) `agent & alive` refreshed at every gate | **(b)** | an eliminated seat could otherwise commit (it now gets `SlotOut` 6103, tested once per match); equals W2's `w3_fresh_elig` |
| A beat that reaches DONE mid-beat (W2 note 2) | (a) keep cranking to the boundary; (b) end the beat at the DONE tick | **(b)** | nothing left to decide; equals W2's `w3_stop_at_done`; after DONE cranks are gated no-ops and `advance_beat` = `MatchOver` 6112 |
| `final_only` | (a) a new instruction; (b) the existing `start_final` gets a gated branch | **(b)** | no new instruction or IDL break; takes a Dealt match, 3 distinct alive slots (`SlotNotAlive` / `InvalidChampion`), roster bot ids, the full `mirror_match` |
| 4-seat minimum | (a) program check; (b) the director's lobby rule | **(b)** | already enforced by rush-core; rosters 12, 6 + 6 and 4 + 8 tested |
| Abort while gated | (a) add `Match` to `advance_beat`; (b) `abort_match` + `abort_arena` | **(b)** | no v1 account change; procedure in interface §5 |
| Batching | (a) one instruction per tx; (b) 6 commits / 12 reveals per tx, advance alone | **(b) allowed** | no semantic change; 4 tx per RUSH beat instead of 25 (reveals + advance is 1,253 B, too big) |

### 8.4 Phase 1 gate evidence (LiteSVM, arena build `10213135…`)

Every match below: chain World = native at the start and at **every** gate; `elig_mask`, `gate_tick`, the events
(`GatedStart`, `IntentCommitted`, `IntentRevealed`, `BeatAdvanced`, `GateReached`, byte layouts of interface §8)
decoded and checked; at DONE the Match is Completed with the champion at placement 1, cranks are no-ops,
`advance_beat` = `MatchOver`, `end_sim` → `NOT_RUNNING`. The dumps were then replayed by **W2's preview engine**
(`services/arena-gateway` `Sim` at `arena-w2` `f2e2132`, read-only, `scripts/w3-preview-check.sh`): **preview =
chain at every gate in all 13 matches (1,833 gates)**, `docs/proof/a3/preview-w3.txt`.

| Match | Roster / intents | Ticks | Champion | Hash | Gates | Result |
|---|---|---|---|---|---|---|
| W2 pin seed 1 | 12 agents, W2 schedule | — | — | (W2: 9,449 / 1 / `8ef9a022db9f26a9`) | 24 | **stops at tick 1,249** (§8.5) |
| W2 pin seed 2 | 12 agents, W2 schedule | 4,684 | 1 | `ea8c9b1f6b0cdd21` | 110 | = W2 pin |
| W2 pin seed 3 | 12 agents, W2 schedule | 10,082 | 9 | `ece4596f5486785a` | 182 | = W2 pin |
| W2 pin seed 4 | 12 agents, W2 schedule | 8,742 | 6 | `53de472bb95205ab` | 168 | = W2 pin |
| random12 seeds 1–6 | 12 agents, random intents (invalid ones, withheld reveals) | 9,025–10,604 | 7, 10, 9, 1, 10, 6 | `docs/proof/a3/gate-random12.txt` | 161–194 each | pass |
| random12 seed 7 | as above | — | — | — | — | **stops at tick 1,408** (§8.5) |
| mixed6 | 6 agents + 6 bots, random | 14,275 | 2 | `52414423eca72f19` | 179 | pass |
| W2 mixed pin seed 1 | 6 + 6, W2 schedule | 9,470 | 1 | `1029d67bbcf94c80` | 145 | = W2 pin (9,470, 1) |
| final_only + Chaos Drop | slots 2, 5, 9; drop bought at the 3rd Final RUSH gate | 1,662 | 9 | `7bb091eb0c45a96b` | 31 | pass; differs from no-drop `0d791792c4be2f92` |

Gated suite: **17 / 18** (`docs/proof/a3/sbf-w3.txt`); the failure is `w2_pins_all_agent_league` at seed 1 (§8.5),
which stops the test before seeds 2–4, so those ran one per run (`W3_PIN=n`, `docs/proof/a3/gate-pins.txt`). Negative tests (doc 06 §9): wrong beat, closed
window, double commit, bad reveal hash, reveal before open, double reveal, advance before reveals, advance before
the gate, non-agent / taken seat, eliminated seat (`SlotOut`), human slot (6102), invalid intent → AUTO, revoked or
expired session → AUTO, reveal without a commit (`NoCommit` 6106), aborted match never ticks, gated tick past the gate = no-op, `MatchOver` after DONE, bad
`start_final` slots: all pass.

Upstream suites on **both** builds (`docs/proof/a3/upstream-w3.txt`): econ 8 / 8 (needs the Magic stand-in
`crates/target/deploy/rush_core_sbf_check.so`; without it `early_champion_refunds_unplayed_qualify` cannot load and
fails on both builds), p6 4 / 4, harden 1 / 1, `cargo test -p fall_rush` 22 / 22 with and without `--features arena`.

### 8.5 Open: a tick no transaction can finish (rush-core; request to core)

In 2 of 13 full League matches one tick needs more than 1.4M CU in a single crank, even at the lowest budget
(1000 work). The diagnostic build showed 31k CU of gate code, then about 1.37M CU inside one
`rush_core::world::step_slice` call. A native profile of the saved World puts it in one bot brain's route planning
(`bots::nav::best_route` → `route_len`), which the work meter does not count. The match cannot go past that tick,
and nothing in the program can split it. Details, repro Worlds (`docs/proof/a3/stall/`) and options:
`docs/proof/a3/stall-core-request.md`. The test now fails at once with the tick, phase and per-piece timings,
instead of resending at 1000 for ever (the first W2-pin run spent 5.5 h doing that).

Live game: not shown either way. A native scan of 12 bots-only seeds found no slice above about 40 µs (the stalls
are about 52 µs), but native µs are only a rough guide to CU.

### 8.6 IDL

`bash scripts/w3-idl.sh` → `docs/arena/interfaces/fall_rush_arena.json` (address `7KUt…gwv4`, 43 instructions,
16 events, 62 errors). Anchor's IDL builder allows one `#[error_code]` enum, so `ArenaError` is declared once
through a `macro_rules!` that expands to the real `#[error_code(offset = 6100)]` enum in every deployed build and
to a plain enum under `idl-build` only; the script appends the 14 gated errors (6100–6113) from the source.

### 8.7 Throughput and CU

Interface §11 (table per match). Cranks are about 95 % of transactions (a 12-agent League is about 12–14k tx
unbatched, about 11.9k batched). The longest match needs about 34 crank tx/s at 30 ticks/s, against 108 tx/s per
sender (doc 17 §6): one sender keeps up; W4 should run two for headroom and failover. Ladder 6000 → 4500 → 2250 →
1000 kept (resends about 0.2–0.4 % of cranks). CU: `commit_intent` 7,530, `reveal_intent` 7,054, `advance_beat`
26–36k, gated no-op crank 10,833, realtime crank in the arena build 161,618; heaviest landed crank 1,399,689.

### 8.8 Not done in Phase 1

- W2 pin seed 1 on chain (and any match that reaches a §8.5 tick): blocked on the core fix.
- R4: done, see §9.

## 9. R4: the gated driver on the local MagicBlock stack, 2026-11-27

Decisions (Akash, 27 Nov): the rush-core stalled-tick fix is approved as option 1 (cheaper route planning, same
results; core owns it, §8.5). The Phase 1 gate passes with W2 pin seed 1 (and random seed 7) open, "blocked on
core"; W3 re-runs both when the fix lands. R4 went ahead (local only).

**What ran.** `scripts/w3-local.sh` (heavy lock; builds `--features arena,localnet` → `.so` `22fb9ce9…`,
1,343,704 B; mb-stack + 2 VRF oracles; the session-keys program cloned read-only from devnet, as P2) →
`tools/keeper/setup.ts` with the keeper's new program switch `FR_PROGRAM=arena` (arena 5, 1 part, 12 InputBufs, the 5
sealed map blobs, delegation) → `tools/arena-w3/run-gated.ts` (MATCHES=3, SEED=1): create_match + delegate_match on
Solana, open_lobby → request_deal (VRF callback) → set_gate (window 10 s default) → join_agent ×12 → start_sim on the
rollup; per beat commit (5 per tx, keeper wallet pays) → reveal (12 per tx; one RUSH beat in eight a seat withholds →
deadline → AUTO) → advance_beat → pipelined cranks with the ladder 6000 → 4500 → 2250 → 1000 → … DONE → end_sim →
finalize_match. Random intents (~20 % AUTO; the round's mode learned from what the program applies, so some are
invalid → AUTO). Every gate's chain World is written as a W3PV1 dump and replayed offline by the W2 preview engine
(`scripts/w3-preview-check.sh`, gateway `arena-w2` `6734964`, v1.1 defaults).

| match | ticks | beats (RUSH) | intents applied / AUTO | withheld reveals | tx commit / reveal / advance | cranks sent (budget drops) | crank CU sample max / avg | beat wall p50 / p95 | wall s / game s | champion, Match on Solana | preview = chain |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 11,907 | 171 (138) | 814 / 339 | 23 | 293 / 138 / 171 | 17,416 (48) | 1,167,639 / 514,651 | 1.0 / 10.1 s | 451 / 397 | 4, completed | start + 171 gates, hash `b70fcd1850978819` |
| 2 | 8,681 | 156 (123) | 749 / 319 | 17 | 280 / 123 / 156 | 11,250 (21) | 1,273,837 / 511,807 | 0.9 / 10.1 s | 324 / 289 | 4, completed | start + 156 gates, hash `3efb567690613ee1` |
| 3 | 9,295 | 181 (148) | 945 / 322 | 24 | 321 / 148 / 181 | 12,947 (35) | 1,082,347 / 521,771 | 1.0 / 10.1 s | 429 / 310 | 5, completed | start + 181 gates, hash `2de17c9205894062` |

**Gate R4: 3/3** full gated 12-agent matches on the local stack; the chain World = the W2 preview replay at the start
and at all 508 gates; every Match committed back to Solana as Completed with its champion. **Local slot time 50.0 ms**
(rollup slots over the match / wall clock). Wall time ≈ 1.1–1.4× game time with this single-process driver (beats
with a withheld reveal wait the full 10 s window, the p95). No tick in these 3 matches needed more than one crank at
budget 1000 (no §8.5 stall); the lowest rung was used in each match. Evidence: `docs/proof/a3/local/`
(`r4-local.json`, `r4-local.log`, `preview-r4.txt`, the three dumps `r4-local-m*.bin`).

Found on the way: 6 commits + a separate fee payer is 1,318 B > 1,232 B, so the driver packs 5 (interface §11 note);
`tools/keeper/setup.ts` needs `tsx` (`packages/shared` uses extensionless imports), so the commands run
`node --import tsx`. The keeper switch leaves the live default unchanged (`FR_PROGRAM` unset = program `4yeh…`,
`programs/target/idl/fall_rush.json`, keys unprefixed).
