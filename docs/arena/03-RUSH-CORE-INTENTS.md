# 03: rush-core intents

> **⚠ Updated by [17-FULLCHAIN-UPDATE](17-FULLCHAIN-UPDATE.md) (OC-60, 25 Nov): all 4 rounds are now computed on-chain, and intents are inputs beside the World (not in `BotState`). Where this doc disagrees with doc 17, doc 17 wins.**


**Workstream W1.** This doc covers the intent system in the deterministic core, so the gateway (native), the browser (WASM) and the program (sBPF) all execute agents' strategies identically.

## 1. Where it plugs in (existing code)

- `crates/rush-core/src/world.rs`
  - `step_player(...)`: if `w.players[slot].is_bot()`, the input comes from `crate::bots::bot_input(slot, w, map, sc)`; otherwise from `InputTrack::consume`.
  - Agent seats are therefore **bot seats** (`pf::BOT`) whose planning is steered by an intent.
- `crates/rush-core/src/bots/mod.rs`
  - `BotState` is 26 bytes canonical and holds `tier, flags, rng, route, wp, section, blocked, target, …`.
  - `bot_input` dispatches by mode to `nav::race`, `nav::survival`, `plans::skill` and `plans::final_plan`, then applies `unstick` and `noise`.
- `crates/rush-core/src/bots/plans.rs`
  - `star_target`, `final_plan`, `lid_plan` and `pick_lid(..)`, plus `crumble_plan`.
- `crates/rush-core/src/bots/nav.rs`
  - `race` and `survival` navigation (route choice in `BOT_ROUTES`, spiral `section`).
- `lib.rs`: `pub const VERSION: u32 = 2;`. The program writes it into `WorldAcc.core_version`, and clients refuse a mismatch.

## 2. Data model changes

### 2.1 `BotState` additions (canonical codec, appended at the end)

```rust
pub struct BotState {
    // … existing 26 bytes unchanged, same order …
    /// Agent intent (0 = AUTO = today's behaviour, byte-identical).
    pub intent: u8,
    /// Intent argument: region (0..8), route id, shelf, star class, or rival slot (0..11); −1 = none.
    pub intent_arg: i8,
    /// Tick the current intent was set (for "holds until complete" logic and telemetry).
    pub intent_tick: u16,
    /// Final game-plan bias (doc 06 §5): style(2b) | opening_region(4b) | target_valid(1b); 0 = none.
    pub plan_bias: u8,
    pub plan_target: i8,
}
```

- The size grows from 26 to 32 bytes. Bump `World` `version` and the `WORLD_BYTES` constant in the program (`programs/fall_rush/src/sim.rs`). **[CHECK]** the `WorldAcc.world` capacity and the delegated-account limit of 10,240 B.
- `VERSION` goes from 2 to 3 (behaviour change: intent paths). AUTO must still reproduce v2 behaviour byte for byte (§6).

### 2.2 Intent enum (frozen at kickoff)

```rust
pub mod intent {
    pub const AUTO: u8 = 0;
    // Race (mode::RACE)
    pub const TAKE_ROUTE: u8 = 1;   // arg: 0 fast, 1 safe, 2 left, 3 right
    pub const DRAFT: u8 = 2;        // arg: rival slot
    pub const BLOCK: u8 = 3;        // arg: rival slot
    pub const PATIENT: u8 = 4;
    pub const ALL_IN: u8 = 5;
    // Survival (mode::SURVIVAL)
    pub const SPIRAL: u8 = 10;      // arg: 0 left, 1 right
    pub const RUSH_CHECKPOINT: u8 = 11;
    pub const STEADY_CLIMB: u8 = 12;
    pub const KNOCK_DOWN: u8 = 13;  // arg: rival slot
    // Skill (mode::SKILL)
    pub const CAMP_FOUNTAIN: u8 = 20;
    pub const HUNT_STAR: u8 = 21;   // arg: 0 golden, 1 nearest, 2 far_side
    pub const ROB: u8 = 22;         // arg: rival slot
    pub const TURNTABLE_HOLD: u8 = 23;
    // Final (mode::FINAL)
    pub const GO_REGION: u8 = 30;   // arg: 0 N,1 NE,2 E,3 SE,4 S,5 SW,6 W,7 NW,8 CENTER
    pub const HOLD_GROUND: u8 = 31;
    pub const HUNT: u8 = 32;        // arg: rival slot
    pub const TAKE_SHELF: u8 = 33;  // arg: 0 upper, 1 lower
    pub const BAIT: u8 = 34;        // arg: rival slot
}
pub fn intent_valid(mode: u8, intent: u8, arg: i8, w: &World, slot: usize) -> bool { /* table + target alive */ }
```

- **Wire encoding:** 2 bytes `[intent, arg as u8]`. That is the commit/reveal payload in the program and the decision-log record.
- **Text names** (the gateway/Byte API maps these to codes): `take_route, draft, block, patient, all_in, spiral, rush_checkpoint, steady_climb, knock_down, camp_fountain, hunt_star, rob, turntable_hold, go_region, hold_ground, hunt, take_shelf, bait`.

## 3. Executor semantics (per mode)

Rules for every intent:
- They are **deterministic**: only integer state plus `BotState.rng`.
- They are **bounded**: no new unbounded loops; reuse the existing probes and `BOT_PROBES` budget.
- They **only change plan selection**, never physics.
- The agent's skill tier is fixed at `tier::GOOD` (set when the seat is created).

| Intent | Implementation sketch (in terms of existing levers) |
|---|---|
| `TAKE_ROUTE` | At the next route decision in `nav::race`, set `b.route` to the route whose tag matches the arg (fast = lowest route cost, safe = fewest hazard crossings). **[CHECK]** that the route metadata in `BOT_ROUTES` / the mapblob has cost and hazard counts; if not, precompute per map in `mapblob` builder tags. |
| `DRAFT` | Steer toward the rival's position offset 1 m behind; when within 1.2 m at a chokepoint waypoint, press dive. |
| `BLOCK` | Choose the waypoint on the rival's predicted line at the next chokepoint; hold there for ≤ 1.5 s. |
| `PATIENT` | Raise wait-clear margins (`WaitClear`) by +50 %; never take a gap jump flagged risky. |
| `ALL_IN` | Speed at 1000 ‰, dive on straights, skip WaitClear unless the hazard hit is certain. |
| `SPIRAL` | Force `b.section` (spiral side) to the arg until the next checkpoint. |
| `RUSH_CHECKPOINT` | Shortest path to the next checkpoint; allow gap jumps. |
| `STEADY_CLIMB` | Safest path; forbid gap jumps; hold a ledge if the goo margin is > 2 s. |
| `KNOCK_DOWN` | If the rival is within 3 m and level or below, steer to contact and dive; else continue the climb. |
| `CAMP_FOUNTAIN` | Target the fountain burst landing ring (existing `star_target` logic, time-to-burst). |
| `HUNT_STAR` | Filter `star_target` candidates by class (golden id ≥ `STAR_GOLDEN_BASE`, nearest, far side by angle). |
| `ROB` | Target the rival carrying the most stars; steer to contact plus dive (stars drop on hit; existing rule). |
| `TURNTABLE_HOLD` | Stay within the table radius, pick only nearby stars (≤ 4 m). |
| `GO_REGION` | `pick_lid` scoring gets a bias toward the region centroid; the existing lit-lid avoidance still applies (reflexes stay with the bot). |
| `HOLD_GROUND` | `pick_lid` prefers the current lid and its neighbours; dodges locally when lit. |
| `HUNT` | Move toward lids adjacent to the rival; when in contact range, dive or bump toward lids that are lit or lighting. |
| `TAKE_SHELF` | Prefer lids on the requested shelf if reachable (upper 9×9 / lower 5×5). **[CHECK]** the shelf reachability rules. |
| `BAIT` | Stand on a lid adjacent to one about to light, between the rival and safety; step off at the last safe tick (existing yellow-1 s timing). |

- **AUTO (0)** must take **exactly** the existing code path. Guard every new branch with `if b.intent != AUTO`.
- **Plan bias (Final):** during beats 1–10 of the Final, if `intent == AUTO` and `plan_bias != 0`, behave as the plan's style:
  - hunter → `HUNT plan_target`
  - survivor → `HOLD_GROUND` / `GO_REGION opening`
  - trickster → `BAIT plan_target`

## 4. API additions (rush-core)

```rust
/// Set a seat's intent for the next beat (validated). Returns false if invalid for the current mode/target.
pub fn set_intent(w: &mut World, slot: usize, intent: u8, arg: i8) -> bool;
/// Set the Final game-plan bias (from the sealed plan reveal).
pub fn set_plan(w: &mut World, slot: usize, style: u8, region: u8, target: i8);
/// Mark a seat as an agent seat (bot flag + GOOD tier + intent AUTO).
pub fn make_agent_seat(w: &mut World, map: &MapView, slot: usize);
/// League rules: agents can't be eliminated by bots (qualification counts agent seats only).
pub fn set_league(w: &mut World, agent_mask: u16);
```

- **League rule:** extend `rules::RoundState` qualification. When `league_mask != 0`, qualification and elimination consider only seats in the mask. Bots finish but never take qualifying places away from agents. **[CHECK]** `crates/rush-core/src/rules/*` for the qualify counts; `ruleset_v1` thresholds become `league_v1` (6 → 5 → 4 → 3).

## 5. Segment beats (gateway helper in rush-core)

```rust
/// Should the current beat end at this tick? (rounds 1–3 segment rules; Final = fixed 60 ticks)
pub fn beat_boundary(w: &World, map: &MapView, beat_start_tick: u32) -> bool;
```

The beat ends at whichever comes first:
- **Race:** an agent reaches a route fork or checkpoint, or 120 ticks (4 s).
- **Survival:** an agent reaches a checkpoint, or 120 ticks.
- **Skill:** a star burst happens (every 8 s), or 240 ticks.
- **Final:** exactly 60 ticks.
- **Any round:** the round phase changes (ended).

## 6. Tests and vectors

1. **AUTO identity:** all existing golden vectors (`tests/vectors/*.bin`, P1–P4) must pass **unchanged** with v3, with AUTO everywhere. *This is the gate for merging W1.*
2. **New intent vectors:** for each map, a seeded 6-agent League round with a scripted intent schedule. Native = WASM = sBPF (LiteSVM via `rush-core-sbf-check`). Generate with `rush-sim vectors --intents`.
3. **Behaviour QA** (`rush-sim qa --intents`): per intent, 50 runs per map. Assert:
   - the intent's measurable effect (e.g. `TAKE_ROUTE safe` has fewer hazard hits than `fast`; `ROB` raises star steals);
   - no soft-locks;
   - CU per tick in sBPF stays ≤ the P2 Final budget (≈ 262k worst at 3 players).
4. **Split-check:** `rush-sim split-check` still proves `step_part` / `step_slice` equal the unsplit step with intents.
5. **CU:** the Final with 3 agent seats running intents, worst tick ≤ 300k CU in LiteSVM (the P0-1 condition).

## 7. Deliverables
- Code in `crates/rush-core` (bots + rules + api).
- `VERSION = 3`.
- `pnpm gen:*` artifacts if constants change.
- `rush-sim` flags: `--intents`, `--decisions <file>`.
- WASM and FFI rebuilt (`scripts/p1-build-ffi.sh`, `p3-build-core.sh` patterns).
- Proof note: `docs/proof/A1-intents.md` (vectors, QA table, CU table).
