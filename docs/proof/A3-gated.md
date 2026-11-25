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
