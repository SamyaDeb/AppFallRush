# A1 — rush-core intents, Rush League rule, segment beats (Arena W1), 2026-11-25

Workstream W1 (`docs/arena/03-RUSH-CORE-INTENTS.md`, as revised by `docs/arena/17-FULLCHAIN-UPDATE.md` §2–4). Built and
measured locally on the 8 GB M2 Air. Nothing deployed; the live program, its arenas, keepers and fallrush.fun untouched.

## 0. Gate: AUTO is byte-identical to the pre-Arena bots

| Check | Result |
|---|---|
| `cargo run -p rush-sim --release -- vectors check` (release) and debug (overflow checks on, `scripts/p1-check.sh`) | fx / collide / motor / hazard / world / drops **OK**, digests unchanged (`a037603d…`, `2f93c515…`, `26021579…`, `2faf4f08…`, `8645acb1…`, `213041e7…`) |
| 24 full 12-bot director matches on the 4 real deal maps + lobby, seeds 1–12, whole tick **and** `SLICE=2000` (the chain's `step_slice`), `rush-sim run --rate 30`: working tree vs **`6a27a18`** (the pre-Arena fullchain merge), built side by side | transcripts **identical** (24/24) |
| Same 6 seeds vs `297659d` (W1 Lid Flip commit) | identical |
| `rules::tests::director_full_match_matches_ts_transcript` and every pre-existing test | pass |
| World layout | unchanged: 2,037 B (cap 2,048); `rc_world_size` 2048; `World::hash` unchanged |

How AUTO stays identical: every new branch is guarded by `!c.intent.is_auto()` (or an intent code match); the League
rule only acts when some slot taking part has `sf::AGENT` (0 in every existing world); `begin_round` keeps the AGENT
bit across its `SlotRules` reset (a no-op when it is 0). No work-meter (`Scene::spend`) call was added on the AUTO path,
so the slice packing on chain is unchanged too.

## 1. What was built

### 1.1 Intents (all 18 + AUTO), `crates/rush-core/src/bots/{intent,nav,plans,mod}.rs`

Intents only change plan selection and steering; physics, reflexes (bars, balls, lit lids) and the waypoint machine
are the existing code. Bounded loops only; integer state; nothing allocated.

| Mode | Intent (arg) | Implementation |
|---|---|---|
| Race | `take_route` (0 fast, 1 safe, 2 left, 3 right) | at section entry (and on a 6-tick glance while still at a route's first two waypoints) pick the section's usable route by: fast = distance to its start + polyline length; safe = summed waypoint risk (WaitClear 4, Door / Jump / JumpToPlatform / Dive 2, Platform 1), length breaks ties; left / right = the route centroid's side of the section's mean travel direction |
| | `draft` (rival) | take the rival's route when it is in the same section; on open ground (Run → Run waypoints, grounded, not on a platform) with the rival ahead within 8 m, slot in 1 m behind it |
| | `block` (rival) | the rival's route as above; rival behind within 6 m → step onto its line to our waypoint, 1.5 m ahead of it |
| | `patient` | the safe route; WaitClear look-ahead margins +50 % |
| | `all_in` | the fast route; WaitClear margins ÷ 3 (D-A1-2 b: agent seats are never race-paced, so ALL_IN is no longer a speed boost) |
| Survival | `spiral` (0 left, 1 right) | the left / right lane of the current floor (see §3, [CHECK] 2) |
| | `rush_checkpoint` | the fast lane |
| | `steady_climb` | the safe lane + margins +50 % |
| | `knock_down` (rival) | rival within 3 m, level or below → steer to contact, dive within 1.5 m |
| Skill | `camp_fountain` | only stars within 8 m of the fountain; else the existing ring fallback |
| | `hunt_star` (0 golden, 1 nearest, 2 far side) | golden: golden ×3, **island stars become targets** (+4 m detour) with the G4.4 spring-pad trip ported from `BotBrain.cs` (`PadFor`, `Flight`, `SteerToIsland`, `FlyTo`, `LeaveIsland`, `OnIsland`; integer, D-A1-4 a); in the 3 s before a golden spawn, only goldens when a non-island golden spot exists; nearest: every star value 1, no crowd penalty; far side: crowd penalty 600 (AUTO 250) + 1 per 6 m from the others' centroid |
| | `rob` (rival) | League: a rival carrying stars within 5 m → run at it, dive within 1.5 m (the League dive steal knocks one loose, D-A1-3); otherwise contest its target star ×3 and its drops ×2 |
| | `turntable_hold` | only stars on the turntable or within 4 m; else back to the table |
| Final | `go_region`, `hold_ground`, `hunt`, `bait`, `take_shelf` | as built in `297659d` (doc 17 §4) |

Agent seats (`sf::AGENT`) are not slowed by `RACE_PACE_PERMILLE` in Race (D-A1-2 b): that pacing exists so on-chain
bots define the round length, and an agent should not need ALL_IN to run at its tier's speed. The island-trip flight
state lives in `BotState::wp` during Skill (`FLIGHT_TAG + island`; Skill never used `wp`), so the layout is unchanged.

`bot_input` treats an intent whose mode is not the round's as AUTO (an intent left over from the previous round of a
director match cannot leak into the next one).

### 1.2 Host API (`bots::intent`)
`Intent {code,arg}` (2-byte wire form), `intent_valid`, `set_intent`, `clear_intents`, `name` / `from_name`,
`make_agent_seat(w, map, slot)` (bot + GOOD + `sf::AGENT` + AUTO), `set_league(w, mask)` (AGENT flags + League
targets when a director match runs), `league_targets(n)` (6 → `[5, 4, 3, 1]`), `beat_max_ticks(w)`,
`BeatMark::at(w, map)`, `beat_boundary(w, map, &mark)`, `random_intent` (vectors / QA), `intents_case_with`.
WASM (`rush-core-wasm/src/abi.rs`): `rc_set_intent` (validated), `rc_set_intents` (12 × 2 raw bytes, for replay of
exactly what the program applied), `rc_intent`, `rc_set_league`, `rc_beat_max`.

### 1.3 Rush League (`sf::AGENT = 1 << 5`), `crates/rush-core/src/rules/{mod,race,timed}.rs`
`rules::league(w)` = some slot taking part has AGENT; `rules::counts(w, league, slot)` = everyone outside the League,
AGENT slots in it. With the League on:
- `begin_round` keeps AGENT across rounds and caps `qualify_count` at the agents taking part;
- Race: only counting slots take qualifying places at the finish and in the timer ranking; bots still finish (DONE,
  place) and are eliminated at the end;
- Survival: a bot may still escape (DONE) but does not use an escape place; escapes / timer ranking qualify agents only;
  the round also ends when no agent is in play;
- Skill / Final: the top-N ranking skips non-agents; the Final ends when ≤ 1 agent is in play.
- **Skill dive steal (D-A1-3, League only):** a diving counting slot touching a rival (same rule distances as the
  pickups: 2 × 310 mm + 150, |dy| < 1 m) who carries stars knocks one loose where the rival stands (the existing drop),
  at most once a second per victim (its `score_tick`, no new state). Outside the League nothing changes.
- **Round ladder (D-A1-1):** `set_league` on an **all-agent roster** (the Arena default: every seat an agent) sets the
  normal ladder `round_targets(n)` (12 → 8, 5, 3, 1); a roster mixing agents and bots gets the League ladder over the
  agents (6 → 5, 4, 3, 1).

### 1.4 Segment beats (doc 03 §5, doc 17 §5)
`beat_boundary(w, map, &BeatMark)` ends a beat at the first of: the round phase changed, `beat_max_ticks` passed
(Race / Survival 4 s, Skill 8 s, Final 2 s = 120 / 240 / 60 at 30 Hz); Race: a counting slot reached a checkpoint
(sections = checkpoints, so this is also every route fork); Survival: a counting bot's floor (`BotState::section`)
changed; Skill: a new star wave began. The doc's signature `beat_boundary(w, map, beat_start_tick)` could not express
"reached a floor" or "a burst happened" without a baseline, so the beat start is a small `BeatMark` the host keeps.

## 2. Vectors and parity

`rush-sim vectors gen --intents` writes only the new files (the P1–P4 files are never rewritten);
`rush-sim vectors check [--intents]` checks them. Kind `KIND_INTENTS = 7`, one file per deal map, map embedded,
8 cases each. A case: a League round at 30 Hz with 6 agent seats + 6 bots on the real map, Skill / Final 0–30 s into
hazard time, beats cut by `beat_boundary`, a random intent schedule per beat (some invalid on purpose: they fall back to
AUTO), 240 ticks; writes mode, beats, the schedule digest, phase, qualified / finished counts, all 12 slot flags and the
World hash. Test `intent_vector_cases_exercise_the_intents`: 8/8, 8/8, 6/8, 8/8 cases end on a different World hash
than the same schedule run as AUTO.

Parity, native = WASM = sBPF, every file (`scripts/p1-check.sh` for native + Node WASM, `scripts/a1-sbf.sh` for
`cargo build-sbf` + LiteSVM 0.9.1; reports `docs/proof/a1/sbf-parity.txt`):

| File | Cases | Digest | native | WASM | sBPF | sBPF CU per case |
|---|---|---|---|---|---|---|
| fx_v1 | 10,000 | `a037603d70eeae9e` | OK | OK | OK | 2,928 |
| collide_v1 | 4,000 | `2f93c5152ba1c6b8` | OK | OK | OK | 14,677 |
| motor_v1 | 2,000 | `26021579e7b65c52` | OK | OK | OK | 50,713 |
| hazard_v2 | 6,000 | `2faf4f08b08867f2` | OK | OK | OK | 2,304 |
| world_v1 | 64 | `8645acb10aa14091` | OK | OK | OK | 6.15 M |
| drops_v1 | 48 | `213041e7246aefa3` | OK | OK | OK | 12.9 M |
| **intents_race_v1** | 8 | `3cf2e817f77975a0` | OK | OK | OK | 220 M (240 ticks × 12) |
| **intents_survival_v1** | 8 | `c6b202b5b53da0da` | OK | OK | OK | 112 M |
| **intents_skill_v1** | 8 | `4954ca75995f2c80` | OK | OK | OK | 96 M |
| **intents_final_v1** | 8 | `4997a42b3a8883fc` | OK | OK | OK | 100 M |

**Split / slice with intents** (`rush-sim split-check --intents --runs 4 --parts 3 --slice 1000 --agents 12`, and
`--agents 6`): full director matches as a League with a random intent schedule re-drawn at every beat, all 4 rounds
to a champion. 12-agent roster (ladder 8 → 5 → 3 → 1): 4 matches, 4,684–10,082 ticks, 94–149 beats, 947–1,500 intents
set; 6-agent + 6-bot roster (5 → 4 → 3 → 1): 2 matches. **`step_slice(1000)` = `step_slice(6000)` on every tick of
every match** (the keeper's "slice size never changes the result"). Whole `step` vs `step_slice` part at the first
work-budget cap (≈ tick 380–410, round 1 start); the bot planner's cap is `min(BOT_WORK, slice limit)` and is not
counted in `capped`, so they can part silently. This is pre-Arena behaviour (whole vs `SLICE=2000` transcripts differ
for all 12 seeds on `6a27a18` too), which is why the chain and every client step with `step_slice`.

## 3. [CHECK] results (doc vs code)

1. **Race route metadata (doc 03 §3 `TAKE_ROUTE`):** `BOT_ROUTES` carries no cost or hazard counts, only waypoints
   (x, y, z, radius, action, arg). Derived at runtime from the waypoints instead (§1.1); no mapblob or builder change.
2. **Survival "spiral side" (`SPIRAL`, "force `b.section`"):** in the code `BotState::section` in Survival is the
   **floor** of the spiral (sections 0–7 on GooTower, picked from the height), not a side; forcing it would send the
   bot to another floor's waypoints. Each floor has 2–3 parallel lanes (inner / outer). Implemented `SPIRAL` as the
   left / right **lane** of the current floor (relative to the travel direction), which keeps the arg meaning.
3. **`ROB` ("stars drop on hit; existing rule"):** only **hazard** knocks drop a carried star
   (`timed.rs` skill tick: `step_result::HAZARD_HIT`); player contact never knocks (`bump` is off in the movement
   config, `separate` only pushes apart). Fixed by the League dive steal (D-A1-3, §1.3).
4. **`HUNT_STAR golden` on StarScramble:** all 3 golden anchors (22–24) are on spring-pad islands and the Rust bot
   port had left island trips out. Fixed by porting them for this intent (D-A1-4 a); AUTO still never makes the trip
   (test `hunt_star_golden_takes_island_trips`: AUTO 0 golden stars in 6 rounds, golden hunters 18).
5. **League qualification ([CHECK] `rules/{race,timed}.rs`):** race places are taken in `race::try_checkpoint` /
   `race::end`; timed modes rank in `survival_rank` / `skill_rank` / `final_rank`; Survival escapes are limited by
   `finished_count`. All five now go through `counts` (§1.3). `begin_round` reset every `SlotRules` (it would have wiped
   the AGENT flag each round): it now keeps that one bit.
6. **The director's targets:** `round_targets(12)` = `[8, 5, 3, 1]`; the League ladder `[5, 4, 3, 1]` is set by
   `set_league` into `DirectorState::targets` (canonical, existing field).
7. **`scripts/p1-check.sh --sbf`** called `/Users/samya/Downloads/FallRush/scripts/heavy-lock.sh` (the Blitz repo).
   Repointed to this repo's own `scripts/heavy-lock.sh` (same script).

## 4. Behaviour QA (`rush-sim qa --intents --runs 50`, raw `docs/proof/a1/qa-intents-50.{txt,json}`)

League round per map at 30 Hz: 6 agent seats (0..5, GOOD) + 6 bots, real intro / countdown, after D-A1-1…4. The
intent arm gives slots 0..2 the intent for the whole round (rival intents aim at slots 3..5, which play AUTO); the
AUTO arm uses the same seeds. Means over 50 seeds × 3 slots. Every arm: **0 bots qualified** (League rule), **0
timeouts** (no soft-locks). `stall` = agent-rounds without 0.5 m of movement for 10 s (normal in Lid Flip).

| Map | Arm | Time (s) | Hits | Falls | Qualified | Other | Rival (slot +3) |
|---|---|---|---|---|---|---|---|
| Race | auto | 63.5 | 2.84 | 0.33 | 0.85 | (unpaced agents; was 77.1 s paced) | dist 22.8 m |
| | take_route fast | **62.3** | 2.73 | 0.27 | 0.87 | | |
| | take_route safe | 63.1 | **2.42** | 0.29 | 0.85 | | |
| | take_route left / right | 63.5 / 62.6 | 3.37 / 2.40 | 0.41 / 0.34 | 0.82 / 0.86 | | |
| | draft | 63.9 | 2.63 | 0.31 | 0.87 | | **dist 16.2 m** (−29 %) |
| | block | 65.2 | 2.55 | 0.33 | 0.81 | | dist 15.5 m, rival qual 0.85 |
| | patient | 68.9 | 3.27 | 0.64 | 0.84 | | |
| | all_in | 61.2 | 2.55 | **0.13** | 0.87 | no longer dominant (D-A1-2) | |
| Survival | auto | 49.5 | 3.97 | 0.51 | 0.46 | height 16.5 m | |
| | spiral left / right | 47.7 / 50.1 | 3.84 / 4.30 | 0.31 / 0.48 | **0.63** / 0.44 | 19.5 / 15.8 m | |
| | rush_checkpoint | 47.8 | 3.80 | 0.33 | 0.62 | 19.3 m | |
| | steady_climb | 48.4 | 4.07 | 0.35 | 0.59 | 19.2 m | |
| | knock_down | 51.2 | 4.35 | 0.48 | 0.47 | 16.8 m | rival qual 0.59 (no gain) |
| Skill | auto | 60 | 1.05 | 0 | 0.50 | score 5.49 | score 5.43 |
| | camp_fountain | | **0.01** | | 0.46 | 5.21 | |
| | hunt_star golden | | 0.63 | **1.02** | 0.53 | **6.76** (island trips; falls in the gap) | |
| | hunt_star nearest | | 0.73 | | 0.33 | 3.98 | |
| | hunt_star far | | 1.21 | | 0.47 | 5.53 | |
| | rob | | 2.87 | | **0.80** | 4.65 | **score 1.53**, qual 0.20 |
| | turntable_hold | | **0.01** | | 0.36 | 4.60 | |
| Final | auto | 99.1 in play | 0.77 | 0.49 | 0.17 | | |
| | go_region NE / CENTER | 90.6 / 102.2 | 0.73 / **3.95** | 0.60 / 0.35 | 0.16 / 0.12 | centre = the sweeper hub | |
| | hold_ground | 95.7 | 0.89 | 0.55 | 0.18 | | |
| | hunt / bait | 77.1 / 84.7 | 0.61 / 0.45 | 0.75 / 0.68 | 0.07 / 0.08 | | rival qual 0.26 / 0.25 |
| | take_shelf upper / lower | 99.8 / 73.9 | 0.87 / 0.07 | 0.47 / 0.52 | 0.19 / 0.04 | lower ranks below upper | |

Measurable effects (doc 03 §6.3): `take_route safe` has the fewest hits (2.42 vs fast 2.73, AUTO 2.84); `fast` is the
quickest route; `draft` closes the gap to its rival by 29 %; `spiral left`, `rush_checkpoint`, `steady_climb` add
≥ 2.7 m of climb; `camp_fountain` / `turntable_hold` nearly remove hazard hits at a score cost; `hunt_star golden`
+23 % score for +1 fall; `rob` takes the rival from 5.43 to 1.53 stars. **Still weak** (honest, tuning candidates):
`block`, `knock_down`, `hunt` / `bait` (the hunter falls more, the quarry does not), `patient` (slower and no safer).
`rob` may now be **too strong** (0.80 qualify): a follow-up could raise the steal cooldown (1 s now).

## 5. CU per tick with intents (LiteSVM, `docs/proof/a1/sbf-intents-cu.md`)

`BENCH_STEP` what 7 = the program's intent path (doc 17 §3): `load_from` → `w.intents` from the instruction's 12 × 2
bytes → whole `step()` → `to_bytes`, one transaction per tick, the sBPF World checked against native **every tick**
(parity OK on all 12,000 ticks). Intent arm: a random valid schedule re-drawn at every `beat_boundary`; AUTO arm: same
seed. 40 s of RUSH per arm.

| Map | Players (agents) | Arm | Beats | CU p50 | CU p95 | CU max |
|---|---|---|---|---|---|---|
| Race (BlockPartyDash) | 12 (6) | auto | 22 | 892,019 | 1,054,899 | 1,635,623 |
| | | intents | 18 | 915,710 | 1,076,840 | 1,971,796 |
| Survival (GooTower) | 12 (6) | auto | 38 | 535,484 | 712,928 | 929,456 |
| | | intents | 32 | 490,167 | 733,359 | 977,848 |
| Skill (StarScramble) | 12 (6) | auto | 5 | 433,856 | 577,580 | 831,130 |
| | | intents | 5 | 537,218 | 789,069 | 978,775 |
| Final (CrumbleShelf) | 12 (6) | auto | 20 | 388,006 | 793,321 | 1,330,461 |
| | | intents | 20 | 388,932 | 737,916 | 1,398,931 |
| **Final** | **3 (3)** | auto | 20 | 136,084 | 218,285 | 270,459 |
| | | **intents** | 20 | 141,335 | 207,527 | **278,600** |

- **Doc 03 §6.5 bar met:** the Final with 3 agent seats running intents, worst tick **278,600 CU ≤ 300,000**.
- 12-player whole ticks exceed one 1.4 M-CU transaction at the worst tick (Race 1.97 M vs AUTO 1.64 M), as known
  from the fullchain research (doc 17 §6): on chain these run through `crank(budget)` / `step_slice`, whose result does
  not depend on the slice size (§2, proven with intents). Intents cost ≈ +1 % p50 on Race, +24 % p50 on Skill (star
  rescoring, island trips), ≈ 0 on Survival and the Final. (Re-measured after D-A1-1…4.)

## 6. Decisions (taken 2026-11-25, Akash)

- **D-A1-1 → every seat is an agent** (Arena default). Built: an all-agent roster plays the normal ladder
  (12 → 8, 5, 3, 1); a mixed roster keeps the League rule (only agents take places) and the League ladder. Test
  `all_agent_roster_plays_the_normal_ladder`.
- **D-A1-2 → (b)**: agent seats are never race-paced; ALL_IN is the fast route + short WaitClear margins.
- **D-A1-3 → League dive steal** (§1.3) + ROB uses it. Test `league_dive_steal_knocks_stars_loose_for_rob`
  (6 rounds: rivals lose 149 stars to robbers vs 10 under AUTO).
- **D-A1-4 → (a)**: spring-pad island trips ported, for `hunt_star golden` only (AUTO unchanged).
- Earlier, unchanged: SPIRAL = lane (§3.2), TAKE_ROUTE metadata from waypoints (§3.1), `BeatMark` (§1.4), the removed
  ALL_IN dive. Open tuning: `rob` steal cooldown, the weak intents in §4.

## 7. Files
- `crates/rush-core/src/bots/{intent,nav,plans,mod,tests}.rs`, `rules/{mod,race,timed}.rs`, `vectors.rs`
- `crates/rush-core/tests/vectors/intents_{race,survival,skill,final}_v1.bin` (new; P1–P4 files untouched)
- `crates/rush-core-wasm/src/abi.rs` (intent exports)
- `crates/rush-core-sbf-check/src/lib.rs` (`KIND_INTENTS`, what 7), `tests/{parity,intents}.rs`
- `crates/rush-sim/src/{main,vectors_cmd,qa,qa_intents}.rs`
- `scripts/a1-sbf.sh` (new), `scripts/p1-check.sh` (lock path)
- Reports: `docs/proof/a1/{sbf-parity.txt,sbf-intents-cu.md,qa-intents-50.txt,qa-intents-50.json}`

## 8. After Fall Rush sync 1 (2026-11-26, merge `a003f3b` of FallRush `main` `d0a7bfe`)
- `scripts/p1-check.sh`: OK (86 tests + 2 ignored, clippy, float scan, 10/10 vector files native and WASM, no_std build).
- Program (`cd programs && cargo test --release -p fall_rush`): 17 + 5 tests pass (incl. the harden #12 tests).
- `cargo build-sbf` of `fall_rush` (live feature set, from this repo): builds, **1,255,376 B**. The live devnet program
  (`03e85a05`) is 1,205,080 B: the Arena copy is larger because its rush-core carries W1 (intents). So an Arena-repo
  build is never byte-identical to the live program; W3's "feature-off .so unchanged" check compares before / after W3
  within this repo.
- FallRush untouched: HEAD `d0a7bfe` and its working-tree status identical before and after.

## 9. C1: bounded CU per `step_slice` (2026-11-27, branch `cp/a-core`)

Finding C1 (`docs/arena/reviews/PHASE1-REVIEW.md`): in 2 of 13 gated matches one bot's step needed > 1.4M CU at
`SLICE_WORK`, so the match stalled. Fixed with **identical-results speed-ups only** (no version gate, no new pins);
the escalation (`WORLD_VERSION_METER`) was not needed. Code: `2249fbc`; bound test: `565e05a`; every result below was
run at `410e506` (rush-core tree clean; files in `docs/proof/a1/c1/`).

### 9.1 What changed (rush-core; every `Scene::spend` keeps its place, amount and order)
- `hazards::sweeper_contact` / `mallet_contact`: the vertical test and an **exact** reach cull run before the pose
  (phase + trig). Bounds proven in the comments (`sweeper_out_of_reach`: bar point `|b| < arm + arm/2^14 + 1` from the
  table's `sin² + cos² ≤ (2^15 + 2)²`; `mallet_out_of_reach`: head inside `pivot ± |arm|` on the swing axis and in y);
  tests `trig_table_norm_bounds` (all 65,536 phases; worst `sin² + cos² = 1,073,808,346`) and
  `culls_are_exact_near_the_reach` (brute force over phases).
- `nav::hazard_at`: a per-path-check `Knock` memo (spinner / mallet defs, sweeper start, ball count decoded once per
  `path_clear` / `path_clear_ahead`, filled after the first probe's `spend`), no `Hazards` copy per probe;
  `ball_near` skips a lane whose box (grown by the test margins) cannot pass (`ball_lane_near`: every `BallK::pos` lies
  in the lane's per-axis box).
- Route planning: `best_route` walks each route once (`metrics`), SAFE skips the length walk of a riskier route than
  the best so far (lexicographic key, same pick), `usable` reads only action / arg and is memoised per section in
  `RouteTable` (`use_sec`, `usable`; `Scene` 3,912 → 3,920 B, test `scene_fits_one_sbf_frame` ≤ 3,936), route words
  read from the section bytes (`MapView::bot_bytes`). The per-section metrics cache in `RouteTable` and the per-`t60`
  pose memo shared by all bots were **not** built: `Scene` has ~170 B left in the 4 KB frame the program builds it in
  (`heap_scene`), and the bound is met without them.
- `bots::diag` (doc-hidden hooks for the harness), `rush-sim c1 stall`, `crates/rush-sim/c1-diff/`.

### 9.2 Identical results
| Proof | Command | Result |
|---|---|---|
| Golden vectors | `rush-sim vectors check` (+ `--intents`), release; debug + WASM in `p1-check.sh` | 10/10 files OK (6 P1–P4 + 4 intent files), digests unchanged |
| AUTO identity vs `6a27a18` (A1 §0 method) | `rush-sim run --rate 30`, seeds 1–12, whole tick and `SLICE=2000`, old built from `git archive 6a27a18` | **24/24 transcripts identical** (`auto-identity.txt`) |
| Differential, full matches with intents | `crates/rush-sim/c1-diff/run.sh matches 1 48` (54ea903 built as `rush_core_old`): League on, rosters all-agents / 6 agents / random, every 4th a gated Final, random intents every beat (1 in 16 arbitrary bytes), random Chaos Drops, `step_slice(SLICE_WORK)` | **48/48 identical**: 396,582 ticks, 950,166 slice boundaries (next, work, capped, World hash), World bytes every tick, 4,875 beats, 38,996 intents set, 9,384 capped steps; all 48 reach DONE (`diff-matches.txt`) |
| Committed gated dumps | `run.sh dumps docs/proof/a3/local/r4-local-m{1,2,3}.bin` (W3PV1, the local-stack R4 run) | **3 files, 508 gates**: old = new = the chain's World at every gate; end hashes `b70fcd18…`, `3efb5676…`, `2de17c92…` = `preview-r4.txt` (`diff-dumps.txt`). The 13 Phase-1 LiteSVM pins' dumps are not committed (E3), so the 48 matches stand in for them. |
| Fuzz, old vs new | `run.sh fuzz 1000000 1` (seeded): per map (6 blobs), `hazard_at` in path-check runs of 1–128 probes sharing the memo with a random work meter / cap (results, work spent, probes left), `ball_near`, `best_route` (all prefs incl. FOLLOW, random routes / positions) | **0 differences**; ≥ 1,000,000 cases each per map (6.0M probes, 19.6k–49k hits on hazard maps; 6M `ball_near`; 6M `best_route`) (`diff-fuzz.txt`) |
| `scripts/p1-check.sh` | | OK: 88 + 4 + 1 + 1 tests (2 ignored), clippy `-D warnings`, float scan, 10/10 vectors native (debug) and WASM, no_std build (`p1-check.txt`) |
| sBPF parity | `cargo build-sbf` + `tests/parity.rs` | 10/10 files OK (`sbf-parity.txt`) |

### 9.3 Native µs (`stall-native-us.txt`, min of 200, back to back, same end hashes)
| Stall World | heavy seat `bot_input` before → after | slice 0 before → after |
|---|---|---|
| stall-1249 (slot 5, PATIENT) | 44.6 → 8.4 µs | 54.5 → 18.1 µs |
| stall-1408 (slot 2, PATIENT) | 48.2 → 8.4 µs | 58.9 → 16.7 µs |
| stall-1783 (slot 5, TAKE_ROUTE 3) | 45.0 → 8.9 µs | 53.8 → 18.7 µs |

### 9.4 The hard bound (sBPF, `tests/bound.rs`, `sbf-bound.txt`)
`[0x20, 8, from, budget, 12 intents]` runs one `step_slice` with the beat's intents; CU = `sol_remaining_compute_units`
around the call (tx CU adds ≈ 30k). Every call is checked against native `step_slice` (next + World bytes).
Fixtures: (a) the 3 stall Worlds; (b) 45 clones (every seat = the heavy seat, 3 glance ticks, 5 intents); (c) 54
"parked" Worlds (12 bots on BlockPartyDash's WaitClear look-ahead points, 3 glance ticks × 6 hazard phases, the
route / margin intents); (d) 30 scan fixtures = the heaviest native slices of 4 League matches on every map. Each
(a)–(c) fixture runs its tick's chain from 0 and a slice from every `from` 1..=12. **2,044 calls, 0 failures.**

| Fixtures | max CU per call | headroom to 1.0M |
|---|---|---|
| stall Worlds (before C1: **1,408,835**, baseline at 54ea903) | 499,662 (stall-1783 from 0, 2,380 work); 525,752 after §9.6 | 500,338 (474,248 after §9.6) |
| clones | 431,493 | |
| parked WaitClear | 465,702 | |
| scan (all maps) | 484,704 | |
| **all** | **499,662** | **500,338** |

Meter honesty: `CU ≤ 130 × work + 250,000` holds for every call; worst `CU − 130·work` = 217,213. By players stepped
in the call: 0 (end of tick only) 192,005 · 1: 209,887 · 2: 209,642 · 3: 217,213 · 4–6: ≤ 204,259. So the unmetered part
is a fixed cost (scene pose + director + end-of-tick ≈ 72–85k, + `separate` / rules when the call ends the tick) plus
≈ 20k per light player beyond `PLAYER_BASE_WORK`; 250,000 = measured worst + ≈ 15 %. Before C1 the heavy seat alone
broke it (worst 1,101,976 over 130·work).

Side effect (`sbf-intents-cu.md`, whole tick per tx): BlockPartyDash intents worst tick 1,971,796 → 1,101,760 CU,
p50 915,710 → 896,691; the 3-agent Final 278,598 (bar ≤ 300,000).

Run: `scripts/c1-bound.sh` (or `scripts/a1-sbf.sh`, which now includes `--test bound`).

### 9.5 Not done / notes
- The bound holds on today's maps and bot tiers with ≈ 2× headroom; it is a measured bound over the fixtures, not a
  proof by construction. A new map with many more hazards / waypoints, or a new tier, should re-run `c1-bound.sh`; if
  it fails, the version-gated meter (review §C1 escalation) is the fallback.
- `rc_hazards` was already exported by `rush-core-ffi` (it `include!`s `rush-core-wasm/src/abi.rs`); added the vector
  test `crates/rush-core-ffi/tests/hazards.rs` (golden `hazards_v1.txt`, 18 cases, 6 maps × 3 seeds) and
  `tests/hazards-wasm.mjs` (the WASM build matches the same golden: OK).

### 9.6 Review fixes (`7a38dc9`, `7bafd2d`; results re-run at `7bafd2d`, `a1/c1/review-*.txt`, `sbf-bound.txt`)
- **Low 1 / Low 2 (overflow and wrap at absurd magnitudes):** every cull now runs only when all the magnitudes it
  and the full test touch are below `hazards::CULL_LIM` = 2^29 mm (sweeper: reach, arm, `qx`, `qz`; mallet: reach,
  arm, head half width, pivot, feet; ball lane: reach, radius, lane ends, probe). Inside, no i32 wrap
  (`mallet_head`, `BallK::pos`, the differences) and no i64 overflow (`lim² < 2^62`, the full tests' sums of
  squares < 2^63) on either side, so the real-number bounds are exact; outside, the pre-C1 full test runs unchanged.
  I did not rely on map validation: `MapView::new` checks section bounds, not coordinate ranges. The mallet / lane
  range bits are computed once per path check (`Knock`) and the probe's once per probe (`mallet_contact_with`,
  `mallet_def_small`, `lane_small`). A first per-call version cost ≈ 155k CU on the stall slice; hoisted, it costs
  ≈ 26k.
- **Tests:** `huge_sweeper_counter_example_is_identical` (reach 2·10^9, arm 1.1·10^9, the capsule on the pivot:
  contact in both), `culls_match_the_full_test_on_extreme_arguments` (200,000 cases vs the 54ea903 functions copied
  into the test; equal, or both panic under overflow checks); `cargo test -p rush-core --release`: 90 + 4 pass
  (2 ignored).
- **c1-diff fuzz** (`run.sh fuzz 250000 11`): plus 250,000 extreme-argument cases × (sweeper, mallet, one ball lane):
  390,470 equal (44,730 contacts), 359,530 both panic, 0 differ. Plus `usable` compared on every route; **no shipped
  map has an unusable route** (0 of 11,500 / 8,500 checks on BlockPartyDash / GooTower), so `run.sh` also builds a
  BlockPartyDash with every gate door closed for good (mode 0, open 10 ticks): 5,500 of 11,500 route checks
  unusable, best_route and usable equal. 0 differences in total.
- **Matches** 101–116: 16/16 identical (113,470 ticks, 297,233 slice boundaries, 11,261 intents set). **Dumps:** 3
  files, 508 gates, old = new = the chain. **Vectors:** 10/10 OK.
- **bound.rs:** each fixture group must run > 0 calls (asserted; an empty stall dir fails); the transaction CU is
  bounded too (≤ 1,300,000). Re-run (`c1-bound.sh` steps under the heavy lock): 2,044 calls, 0 failures. Max CU per
  call: stall 525,752 · clones 456,732 · parked 490,802 · scan 511,179; headroom 474,248; max transaction 555,936; the
  worst CU − 130·work is 224,534 (allowance 250,000).
- `scene_fits_one_sbf_frame` lives in `crates/rush-sim/src/c1.rs` and asserts `size_of::<Scene>() ≤ 3,936` B (3,920
  now).
