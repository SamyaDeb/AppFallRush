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
   join_agent ×12 (4 per tx) → start_sim → per beat commit / reveal / advance + adaptive crank → end_sim → finalize), random
   intents, writes each gate's World bytes for an offline native replay (the §5.2 check, from chain data).
4. Run it on the **local MagicBlock stack** (`scripts/p2-local.sh` pattern, under heavy-lock): 3 full gated matches,
   replay equal at every gate; measure the local slot time. **Done in R4 (§9).** Steps 1–3 done (IDL committed,
   `FR_PROGRAM=arena` switch, `run-gated.ts`). (Refreshed 2026-11-27, Phase 2: 12 agent seats; sizes below are the
   v1.2-P arena build, §10.3.)

**Devnet (needs OK):**

| Step | Command / action | Cost (devnet SOL) |
|---|---|---|
| Deploy | `solana program deploy programs/target/deploy/fall_rush_arena.so --program-id programs/target/deploy/fall_rush_arena-keypair.json --max-len 1500000 -u devnet -k <deployer>` | program data ≈ **10.44** locked (1.5 MB max-len, room for W3c); the buffer (≈ 9.41 for the v1.2-P arena `.so` of 1,351,552 B; W3c adds to it, §11) is refunded after the deploy, so ≈ **19.9 needed at the peak** |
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
chain at every gate in all 13 matches (1,833 gates)**, `docs/proof/a3/preview-w3.txt`. **Correction (E1, §10.2):
`preview-w3.txt` holds 13 dumps with 1,935 gates in total, and they are not the 13 rows below.**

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

Upstream suites on **both** builds (`docs/proof/a3/upstream-w3.txt`): econ 8 / 8 (**correction, E4: the committed
file shows 7 / 8 on both builds; the re-run is in §10.3**; needs the Magic stand-in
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

## 10. Phase 2 (doc 18 R3 / R6): review fixes P1–P8 and evidence fixes E1–E8, 2026-11-27

Started on `arena-p2` (`6485444`, uncommitted), imported, built and verified on `cp/b-program` (from `arena` `54ea903`;
worktree `~/Downloads/cp-b-program`). Interface **v1.2 DRAFT** (v1.2-P = these fixes; v1.2-W3c = §11, not on this branch)
(`docs/arena/interfaces/program-gated.md`, changelog). Every result below is tied to a clean commit in
`docs/proof/a3/p2/` (written by `scripts/p2-suites.sh`, which refuses a dirty tree).

### 10.1 Program fixes (each with its LiteSVM test in `crates/rush-core-sbf-check/tests/gated.rs`)

| ID | Fix | Test |
|---|---|---|
| P1 | crank at the beat's first tick with `drop_cut` ahead of the World's drops and no valid DropQueue = no-op `BAD_ACCOUNTS` (World unchanged) | `v12_crank_refuses_a_wrong_drop_queue` (another arena's or an old match's DropQueue look-alike: refused, review L2); and `v12_drops_need_the_drop_queue_and_a_writable_match` |
| P2 | `advance_beat` requires the DropQueue PDA (`BadDropQueue` 6114 when left out or replaced, also by another program account) | same |
| P3 | gated crank needs Arena, World, EventLog, Match writable and the arena's own EventLog (review M1); the Arena build's realtime tick checks the same (behind `arena`, so the live build is unchanged) | `v12_crank_needs_the_arenas_own_event_log` (another arena's EventLog, the World in its place, a read-only realtime Match: all `BAD_ACCOUNTS`, nothing written); and same: a read-only-Match crank before **every** crank of a `final_only` match (incl. the DONE tick) is refused, the Match ends Completed; read-only EventLog / World refused |
| P4 | at the gate `beat_deadline_slot = max(deadline, now + window_slots)` (`min_post_gate_slots` = `window_slots`, no config field) | `v12_deadline_runs_from_the_gate`: the clock passes the advance-time deadline mid-beat; crank-to-gate + advance never lands; full window after the gate; a commit lands, advance = `DecisionOpen` |
| P5 | `join_agent` zeroes the seat's ring (picked over "open_lobby needs all 12" (an account-list change for every lobby) and "tag records with matches_run" (a layout change): no account or layout change, and every seat that can commit passes `join_agent` in its lobby; red-teamed and kept, ruling CP-01) | `v12_no_old_intent_record_in_a_new_match`: open_lobby without slot 0's InputBuf, the old revealed record is there, join_agent clears it, the new match's beat-0 commit lands; `v12_stale_ring_on_a_seat_that_never_joined` (CP-01): a seat left out of open_lobby and never joined keeps its old record, cannot commit (6102) or re-reveal (6109), never enters `cur_intents` / `live_mask`, and every gate's World equals the same match on a clean arena |
| P6 | `over` byte (1560): DONE / Aborted → commit / reveal / advance `MatchOver`; a crank that sees the Match Aborted sets it, and (lead decision) `abort_arena` on a GATED arena sets it; abort procedure = `abort_match` + `abort_arena` in one transaction (interface §5) | `v12_nothing_after_abort_match` (after one crank, before `abort_arena`); `v12_abort_in_one_transaction` (`over = 2` and 6100 right after `[abort_match, abort_arena]`; the bridge's `[abort_match, crank, abort_arena]` also gives `over = 2`: 38,735 CU, 935 B); after DONE in the P1 test |
| P7 | `set_gate(REALTIME)` refused while `agent_mask ≠ 0` | `v12_no_realtime_switch_with_agents_seated` |
| P8 | GATED arena: `join_lobby` refused; `set_gate(GATED)` refused with humans seated; gated starts require `human_mask == 0` | `v12_humans_never_in_a_gated_match`, `seat_rules`, `invalid_intent_auto_and_human_slot` |
| P9 | W3c, §11: **not on this branch** (moved to `cp/e-settle`) | — |
| (D) | bridge question: the gate World does not depend on the crank budgets (interface §14) | `v12_gate_world_independent_of_crank_budgets`: keeper ladder vs bridge-style `b − nonce % 32` budgets (some < 1000, clamped to 1000), equal World + `gate_tick` at every gate |
| P10 | unchanged rule: never deploy the live id from this repo | — |
| P11 | documented as known properties + proposed mitigation (interface §13), not built | — |

### 10.2 Evidence fixes

| ID | What | Now |
|---|---|---|
| E1 | §8.4 said "13 matches, 1,833 gates" | `preview-w3.txt` sums to **1,935 gates over 13 dumps**: final-drop 31, final-nodrop 31, mixed6 179, random12 s1–s6 193 / 194 / 178 / 180 / 183 / 161, w2-mixed-seed1 145, w2-seed2 110, w2-seed3 182, w2-seed4 168. They are not §8.4's 13 rows: the table counts the two stalled matches (W2 pin seed 1, random seed 7: no dump) and leaves out final-nodrop. §8.4's "1,833" is wrong; read 1,935 over these 13 dumps. |
| E2 | `docs/proof/a3/local/r4-local.log` not committed | committed, copied unchanged from `~/Downloads/fall-rush-arena-w3/docs/proof/a3/local/` (byte-identical to the `arena-p2` copy; only public keys / PDAs and counts in it, no secret) |
| E3 | LiteSVM preview dumps not committed | the Phase 2 suite rewrites them; committed gzip'd in `docs/proof/a3/p2/dumps/` with `dumps.sha256`; the Phase 1 dumps no longer exist on disk |
| E4 | "econ 8/8 with the Magic stand-in" (the file showed 7/8) | the stand-in is built by `p2-suites.sh`; result in §10.3 as the file shows it |
| E5 | `+dirty` runs | `p2-suites.sh` refuses a dirty tree; every report carries the commit |
| E6 | the line-masking identity checker | replaced by a byte-identity check (§12) |
| E7 | `heavy_slice_scan` / `stall_replay` counted as passes; random seed 7 left out silently | both `#[ignore]` with a reason: env-gated **diagnostics**, reported as ignored, never as passes; `gate_random_12_agent_league` runs seeds 1–6 only and says so: **random seed 7 stalls (tick 1,408) until core's C1 lands**; the W2 pins run one seed per process so seed 1's stall (tick 1,249) is reported as a failure |
| E8 | "AUTO 79 µs" in `stall-core-request.md` | corrected there: AUTO 34–39 µs, the intents 50–56 µs (the intents tip it) |

### 10.3 Suite results at the clean commit

All at `66db6dd` (clean tree; `bash scripts/p2-suites.sh`), files in `docs/proof/a3/p2/`:

| What | Result | File |
|---|---|---|
| sBPF builds | live `fall_rush.so` 1,255,376 B (`01e71c89…`), arena `fall_rush_arena.so` **1,351,552 B** (`0e348082…`; 148,448 B under `--max-len 1500000`) | `builds.txt` |
| E6 strict identity | live build **byte-identical** to the `3638c6b` baseline (`ace4dcef…`, both), and the `localnet` build too; baseline built twice = identical; the `CRANK_MAX_WORK` 6000 → 6001 mutant differs (2 bytes) | `identity.txt` |
| P-fix tests are real | each fix undone alone → its test **fails**: 14/14 (P1–P8; P1b DropQueue filter, P3b/P3d EventLog identity gated/realtime, P3c realtime writable Match, P6b `abort_arena` sets `over`, P6c advance's `over` check) | `mutants.txt` |
| gated suite (arena) | **26 passed, 0 failed, 2 ignored** (`heavy_slice_scan`, `stall_replay`: env-gated diagnostics, not passes); `w2_pins_all_agent_league` run one seed per process: seeds 2, 3, 4 pass; **seed 1 fails** (the crank fails at budget 1000 at tick 1,248, C1); `gate_random_12_agent_league` runs seeds 1–6 only (**seed 7 stalls**, C1) | `gated.txt` |
| upstream, live build | econ **8/8** (incl. `early_champion_refunds_unplayed_qualify`, with the Magic stand-in and the devnet fixtures by hash), p6 4/4, harden 1/1 | `upstream.txt` |
| upstream, arena build | econ 8/8, p6 4/4, harden 1/1 | `upstream.txt` |
| `cargo test -p fall_rush` | 22/22 (17 + 5) without and with `--features arena` | `host.txt` |
| W2 preview replay (gateway `arena-w2` `6734964`) | **13 dumps, 1,935 gates**: preview = chain at the start and at every gate (stall snapshots excluded: not gate dumps) | `preview.txt` |
| dumps (E3) | the 13 gate dumps gzip'd (408 KB) + `dumps.sha256` | `dumps/` |
| CU / sizes | `commit_intent` 8,360 · `reveal_intent` 7,884 · `advance_beat` 38,594 (rules test; 30.6–31.1k in the `final_only` match) · gated no-op crank 10,638 · realtime crank(6000) 161,404 · `final_only` crank max 302,146 (avg 132,410); commit 282 B, reveal 267 B, crank 874 B; 12 reveals in one tx 1,026 B (94,608 CU); 12 reveals + advance 1,286 B (over 1,232: send apart) | `cu.txt` |

Diagnostics run during the work (not evidence): a first identity run built the three trees at three paths and
differed (4,436 bytes: function layout); a bisect at one path showed baseline and HEAD identical there, so the cause
is the path (§12), and the script now builds at one path. An earlier suite run at `c073108` had econ / p6 fail
for a missing gitignored fixture (`tests/fixtures/mpl_core.so`, devnet dump); the suite now checks the fixtures and
prints their hashes.

## 11. W3c: Crown → ArenaVault, `claim_crown` (`cp/e-settle`, ruling CP-02)

Built from the `arena-p2` sketch (`vault.rs`) with the lead's ruling CP-02: a **data-less vault PDA**
`["vault", arena]` (Metaplex Core owner of agent Crowns; never created, never committed), the **record in the
receipt extension** of the Match (`Receipt._reserved`), the **claim key = `join_agent`'s `wallet`**
(authority-bound and disclosed; an owner-signed binding or registry is Akash's later decision, not built).
Interface v1.2 §12.

CP-02 mandatory fixes and their tests (`crates/rush-core-sbf-check/tests/gated.rs`):

| Fix | Test |
|---|---|
| (1) `join_agent` refuses a wallet without a callsign; VAULT only with a non-zero id16 (no stranded Crown) | `w3c_no_stranded_crown` (6113 at join; with id16 zeroed the receipt is NO_CROWN, no VAULT, nothing to mint) |
| (2) GATED xflag at the gated start; both finalize paths refuse a Completed gated match without a WRITTEN receipt | `w3c_gated_finalize_needs_the_receipt` (`ReceiptNotReady` on `finalize_match` and `finalize_match_action`; an Aborted one passes the program's checks) |
| (3) item 13 CU: `mint_rewards(13)` **82,011 CU**; action budget +30,000 for item 13 (140,000) | measured in `w3c_agent_crown_to_the_vault_and_claim` |
| (4) docs: `wallets[slot]` is written in W3c (interface §4, `gate.rs`) | — |
| (5) xflag BOUND = 4 reserved, `_reserved[228..288]` free | documented (interface §12, `vault.rs`) |
| (6) cluster byte: a mainnet build needs 2 | documented |

Settlement gate: `w3c_agent_crown_to_the_vault_and_claim`: an all-agent `final_only` match (72 beats) settles: markets
settled, receipt written (agent mask, arena, claim key, id16, VAULT), the human Crown path refuses, the vault Crown
mints only to the vault (Core owner = vault), no second mint; `claim_crown` refuses a wrong key, a wrong domain
(cluster byte), a wrong domain tag, a wrong callsign, a front-run (another claimant sending the signed claim), Ed25519
offsets pointing outside the instruction, then succeeds (**44,125 CU**, the claimant owns the Crown, CLAIMED) and a
replay fails `AlreadyClaimed`. `w3c_aborted_gated_match_refunds`: an aborted gated match refunds the stake in full and
owes no Crown. The Ed25519 precompile runs in LiteSVM through litesvm's `precompiles` feature (added to
`rush-core-sbf-check`; it changes `crates/Cargo.lock`).

Not verified: whether a failing post-undelegate Magic Action still leaves the Match undelegated (LiteSVM has no Magic
program: devnet-unverified); the Magic Action itself (only `mint_rewards(13)`, which it runs, is measured).

Review fixes on `cp/e-settle` (lead's review M2–M4, L3, L4), each with a test and a mutant:
M2 `w3c_gated_start_needs_the_econ_accounts` (the gated start takes `drop_queue, market_0 … market_4`, 6114 when
missing / swapped / a look-alike); M4 `w3c_magic_action_item_13` (the handler `mint_rewards_action([13])` called as the
validator calls it: escrow PDA as signer with LiteSVM sigverify off; **102,442 CU** with a pre-funded Crown PDA to
drain, 22,879 CU as a no-op; the treasury receives the drained pre-fund, asserted). **Not proven by it (devnet
run):** the Magic program's CallHandler account injection and ordering (the test builds the account list itself, in the
order `finalize_match_action` declares), the real CU charged on the validator, and the commit + undelegate that the
action rides with; L4
`w3c_prefunded_crown_pda_does_not_block` (a pre-funded `["crown", match]` is drained to the treasury; the human Crown
path in live code keeps the issue: reported, not changed); L3 `w3c_claim_introspection_rules` (two signatures,
precompile not immediately before, claim at index 0, offsets into another instruction carrying a valid signature:
all `BadClaim` 6115; replay `AlreadyClaimed` 6116). M3 (tools, not run here): `tools/arena-w3/run-gated.ts` now sets up
econ, passes the econ accounts to the gated start, writes the receipt, finalizes with `finalize_match_action` and runs
the mint retry; `tools/keeper/econ.ts` `mintRewards` retries `what = 13` to the vault for a VAULT receipt
(`FR_PROGRAM=arena` only; the live path unchanged). Mutants W1–W9 (CLAIMED, the u16::MAX rule, one signature, the
previous-instruction index, VAULT needs id16, the GATED receipt rule, econ at the gated start, wallet needs a
callsign, the pre-fund drain): each caught.

**CP-07** (markets.md §10.1 / §10.2 with the lead's corrections; interface "CP-07"): Champion bets refused on a GATED
arena while RUSH or the open beat has reveals (`cp07_champion_locked_while_reveals_or_rush`); one-beat drop lag,
`drop_next` at 1467 (`v12_drops_need_the_drop_queue_and_a_writable_match`, `v12_crank_refuses_a_wrong_drop_queue`,
`gate_final_only_with_chaos_drop` updated); `buy_drop` refused once `over ≠ 0` (`cp07_drop_refused_when_it_cannot_land`);
`cp07_gates_after_the_last_rush_beat`: 9 gates follow the last RUSH gate of a `final_only` match (an advance always
follows it). Mutants C1–C4. All arena-only; the live build stays byte-identical (below).

**On `arena-cp` with core's C1 (`cp/e-settle` rebased onto `198ccd8`), suite at `f746af6`** (clean,
`P2_DIR=docs/proof/a3/w3c W2_GATEWAY=services/arena-gateway`; files in `docs/proof/a3/w3c/`):
- identity: live and `localnet` builds **byte-identical** to the baseline = `3638c6b`'s `programs/` + HEAD's
  `crates/rush-core` (C1 changed rush-core: the check isolates the program's own changes); mutant detected;
- mutants **27/27** caught (P1–P8 + P1b/P3b/P3c/P3d/P6b/P6c + W1–W9 + C1–C4);
- gated **37 passed, 0 failed, 2 ignored** (diagnostics); `gate_random_12_agent_league` runs **seeds 1–7: seed 7
  finishes**; W2 pins seeds **1, 2, 3, 4 all pass (seed 1 finishes with C1)**;
- econ 8/8, p6 4/4, harden 1/1 on both builds; `cargo test -p fall_rush` 22/22 both;
- preview with the in-tree gateway (`services/arena-gateway`): **15 dumps, 2,271 gates**, preview = chain at every
  gate (its "+dirty" label is this report directory being rewritten during the run);
- `.so`: live 1,262,144 B (rush-core grew), arena **1,405,088 B** (94,912 B under `--max-len 1500000`).
(An earlier run at `82bd24f`, before CP-07, gave the same pattern: 34/0/2, 23/23 mutants, 1,403,144 B.)

## 12. The live build is byte-identical (E6)

**rush-core (review L-1):** C1 changed `crates/rush-core`; that the new rush-core gives identical results is Track A's
proof (A1 §9: vectors, fuzz, replays, the sBPF bound), not this script's: here the baseline takes HEAD's rush-core,
so this check covers only the program's own changes. Builds use `--locked`.

**What the baseline is (review L6):** `3638c6b` = the `arena` tree right before W3 (A3 §8.2): the harden fixes plus
W1's rush-core (`VERSION = 3`). It is **not** FallRush `main` / the deployed live `.so` (that carries rush-core
VERSION 2): by design, the check proves that W3 + Phase 2 add nothing to the feature-off build of *this* repo, not
that this repo's live build equals the deployed program (P10: the live id is never deployed from this repo). The
`localnet` build (live id, local VRF test queue) is checked the same way. When core's C1 changes `crates/rush-core`,
the baseline must become `3638c6b` with that rush-core, or the check fails by construction.

`scripts/p2-identity.sh` takes the baseline `3638c6b` (A3 §8.2: `arena` before W3) and HEAD as `git archive`s and
builds, in **one** source directory with **one** target directory, one after the other: baseline, HEAD, HEAD with one
u32 constant argument changed (`CRANK_MAX_WORK` 6000 → 6001, the `clamp` bound in `crank`), baseline again. It
requires baseline == HEAD byte for byte (no masking, no normalisation), baseline (first) == baseline (last), and
HEAD ≠ mutant. Paths are also remapped (`--remap-path-prefix`), and no build path may appear in the binary.

Why one directory: cargo's package id of a path dependency carries its absolute path, and it feeds `-C metadata`
(symbol hashes, hence function layout). Identical sources built at two paths gave .so files that differ in
4,436 bytes (`.text` 4,397, `.rodata` 16, `.rel.dyn` 23; same size), remapping or not; at one path, every step of a
bisect from the baseline to HEAD gave the same file.

Why it can hold: every Arena-only addition to a live-compiled file (`lib.rs`, `sim.rs`) sits on an existing line or
after the file's last live line, so no line number (panic `Location`s, Anchor `source!()` in `require!`) moves
(`git diff -U0 3638c6b -- programs/fall_rush/src/{lib,sim,econ}.rs` shows only `-N +N` hunks and end-of-file
additions); `gate.rs` is not compiled in the live build.

Result at `66db6dd` (`docs/proof/a3/p2/identity.txt`): baseline and HEAD both `ace4dcef…`, 1,255,376 B:
**BYTE-IDENTICAL**; the baseline twice: identical; the mutant `e8143f5e…`: **detected** (2 bytes differ).
`scripts/w3-identity.py` (the masking checker) is retired. Note: these hashes differ from `builds.txt`'s
(`01e71c89…`), which is built in the worktree's own path: compare like with like.
