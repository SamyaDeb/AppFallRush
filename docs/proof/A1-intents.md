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
| | `all_in` | the fast route; full stick (no tier speed scale, no `RACE_PACE_PERMILLE`); WaitClear margins ÷ 3 |
| Survival | `spiral` (0 left, 1 right) | the left / right lane of the current floor (see §3, [CHECK] 2) |
| | `rush_checkpoint` | the fast lane + full stick |
| | `steady_climb` | the safe lane + margins +50 % |
| | `knock_down` (rival) | rival within 3 m, level or below → steer to contact, dive within 1.5 m |
| Skill | `camp_fountain` | only stars within 8 m of the fountain; else the existing ring fallback |
| | `hunt_star` (0 golden, 1 nearest, 2 far side) | golden: in the 3 s before a golden spawn, only goldens (else wait at the golden spots' centroid); nearest: every star value 1, no crowd penalty; far side: crowd penalty 600 (AUTO 250) + 1 per 6 m from the others' centroid |
| | `rob` (rival) | contest the rival: its current target star ×3, dropped stars within 4 m of it ×2 |
| | `turntable_hold` | only stars on the turntable or within 4 m; else back to the table |
| Final | `go_region`, `hold_ground`, `hunt`, `bait`, `take_shelf` | as built in `297659d` (doc 17 §4) |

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
| **intents_race_v1** | 8 | `194c9816934eca4a` | OK | OK | OK | 220 M (240 ticks × 12) |
| **intents_survival_v1** | 8 | `ef2939f54688dd1d` | OK | OK | OK | 112 M |
| **intents_skill_v1** | 8 | `a294099029c57148` | OK | OK | OK | 96 M |
| **intents_final_v1** | 8 | `4997a42b3a8883fc` | OK | OK | OK | 100 M |

**Split / slice with intents** (`rush-sim split-check --intents --runs 4 --parts 3 --slice 1000`): 4 full 12-slot
director matches as a League (6 agent seats, ladder 5 → 4 → 3 → 1), a random intent schedule re-drawn at every beat
(108–147 beats, 550–746 intents set per match), all 4 rounds through the director to a champion (always an agent
seat: slots 1, 3, 5, 0). `step_slice(1000)` = `step_slice(6000)` on **every tick of every match** (10,089–11,923
ticks); whole step = 3 parts = slice until the first work-budget cap (≈ tick 400, round 1 start, the same point as
the plain `split-check` without intents: by design, as P2).

## 3. [CHECK] results (doc vs code)

1. **Race route metadata (doc 03 §3 `TAKE_ROUTE`):** `BOT_ROUTES` carries no cost or hazard counts, only waypoints
   (x, y, z, radius, action, arg). Derived at runtime from the waypoints instead (§1.1); no mapblob or builder change.
2. **Survival "spiral side" (`SPIRAL`, "force `b.section`"):** in the code `BotState::section` in Survival is the
   **floor** of the spiral (sections 0–7 on GooTower, picked from the height), not a side; forcing it would send the
   bot to another floor's waypoints. Each floor has 2–3 parallel lanes (inner / outer). Implemented `SPIRAL` as the
   left / right **lane** of the current floor (relative to the travel direction), which keeps the arg meaning.
3. **`ROB` ("stars drop on hit; existing rule"):** only **hazard** knocks drop a carried star
   (`timed.rs` skill tick: `step_result::HAZARD_HIT`); a player's dive into a rival drops nothing. A chase-and-dive
   ROB measured badly (own score 1.95 vs AUTO 5.49, rival 7.13 vs 5.43, 50 runs). ROB is now "contest the rival's
   star" (§1.1), which is honest but weak (§4). A real steal needs a rules change — decision for you (§6).
4. **`HUNT_STAR golden` on StarScramble:** the map has golden stars (every 15 s, value 3), but all 3 golden anchors are
   on spring-pad islands, and the bot port never makes island trips (`bots/mod.rs`: "island stars … not ported"). So
   the intent is a measured no-op on this map (identical to AUTO in 50/50 runs).
5. **League qualification ([CHECK] `rules/{race,timed}.rs`):** race places are taken in `race::try_checkpoint` /
   `race::end`; timed modes rank in `survival_rank` / `skill_rank` / `final_rank`; Survival escapes are limited by
   `finished_count`. All five now go through `counts` (§1.3). `begin_round` reset every `SlotRules` (it would have wiped
   the AGENT flag each round): it now keeps that one bit.
6. **The director's targets:** `round_targets(12)` = `[8, 5, 3, 1]`; the League ladder `[5, 4, 3, 1]` is set by
   `set_league` into `DirectorState::targets` (canonical, existing field).
7. **`scripts/p1-check.sh --sbf`** called `/Users/samya/Downloads/FallRush/scripts/heavy-lock.sh` (the Blitz repo).
   Repointed to this repo's own `scripts/heavy-lock.sh` (same script).

## 4. Behaviour QA (`rush-sim qa --intents --runs 50`, raw `docs/proof/a1/qa-intents-50.{txt,json}`)

League round per map at 30 Hz: 6 agent seats (0..5, GOOD) + 6 bots, real intro / countdown. The intent arm gives slots
0..2 the intent for the whole round (rival intents aim at slots 3..5, which play AUTO); the AUTO arm is the same seeds.
Means over 50 seeds × 3 slots. Every arm: **0 bots qualified** (League rule), **0 timeouts** (no soft-locks).
`stall` = agent-rounds without 0.5 m of movement for 10 s (normal in Lid Flip: standing on a safe lid).

| Map | Arm | Time (s) | Hits | Falls | Qualified | Other | Rival (slot +3) |
|---|---|---|---|---|---|---|---|
| Race | auto | 77.1 | 4.07 | 0.59 | 0.84 | | dist 28.2 m |
| | take_route fast | **75.2** | 3.98 | 0.46 | 0.85 | | |
| | take_route safe | 76.3 | **3.89** | **0.40** | 0.88 | | |
| | take_route left / right | 79.4 / 78.9 | 4.85 / 4.51 | 0.81 / 0.83 | 0.82 / 0.81 | lateral lanes are longer | |
| | draft | 76.8 | 3.74 | 0.65 | 0.81 | | **dist 22.4 m** (−21 %) |
| | block | 83.6 | 4.49 | 0.79 | 0.81 | | dist 21.3 m, rival qual 0.86 (no gain) |
| | patient | 79.8 | 4.25 | 0.65 | 0.86 | | |
| | all_in | **60.8** | 2.39 | 0.09 | **0.97** | dominant (D-A1-2) | rival qual 0.70 |
| Survival | auto | 49.5 | 3.97 | 0.51 | 0.46 | height 16.5 m | |
| | spiral left / right | 47.7 / 50.1 | 3.84 / 4.30 | 0.31 / 0.48 | **0.63** / 0.44 | 19.5 / 15.8 m | |
| | rush_checkpoint | 47.3 | 4.03 | 0.33 | 0.60 | 19.4 m | |
| | steady_climb | 48.4 | 4.07 | 0.35 | 0.59 | 19.2 m | |
| | knock_down | 51.2 | 4.35 | 0.48 | 0.47 | 16.8 m | rival hits 4.08, qual 0.59 (no gain) |
| Skill | auto | 60 | 1.05 | 0 | 0.50 | score 5.49 | score 5.43 |
| | camp_fountain | | **0.01** | | 0.46 | 5.21 | |
| | hunt_star golden | | | | | **= auto** (goldens on islands, §3.4) | |
| | hunt_star nearest | | 0.73 | | 0.33 | 3.98 | |
| | hunt_star far | | 1.21 | | 0.47 | 5.53 | |
| | rob | | 1.07 | | 0.43 | 4.76 | score 5.57, dist **5.6 m** (vs 7.3) |
| | turntable_hold | | **0.01** | | 0.36 | 4.60 | |
| Final | auto | 99.1 in play | 0.77 | 0.49 | 0.17 | | |
| | go_region NE / CENTER | 90.6 / 102.2 | 0.73 / **3.95** | 0.60 / 0.35 | 0.16 / 0.12 | centre = the sweeper hub | |
| | hold_ground | 95.7 | 0.89 | 0.55 | 0.18 | | |
| | hunt / bait | 77.1 / 84.7 | 0.61 / 0.45 | 0.75 / 0.68 | 0.07 / 0.08 | | rival qual 0.26 / 0.25 |
| | take_shelf upper / lower | 99.8 / 73.9 | 0.87 / 0.07 | 0.47 / 0.52 | 0.19 / 0.04 | lower ranks below upper (tiebreak) | |

Measurable effects (doc 03 §6.3): `take_route safe` has fewer hits (3.89) and falls (0.40) than `fast` (3.98 / 0.46)
and AUTO; `fast` is the quickest route; `draft` closes the gap to its rival by 21 %; `spiral`, `rush_checkpoint`,
`steady_climb` each change climb height by ≥ 2.7 m; `camp_fountain` / `turntable_hold` nearly remove hazard hits at a
score cost. **Weak or counter-productive** (honest): `block`, `knock_down`, `rob` (no steal mechanic), `hunt` /
`bait` (the hunter falls more, the quarry does not), `hunt_star golden` (no-op on this map). These are trade-offs an
agent can choose, not failures of determinism; tuning them is D-A1-2…4.

## 5. CU per tick with intents (LiteSVM, `docs/proof/a1/sbf-intents-cu.md`)

`BENCH_STEP` what 7 = the program's intent path (doc 17 §3): `load_from` → `w.intents` from the instruction's 12 × 2
bytes → whole `step()` → `to_bytes`, one transaction per tick, the sBPF World checked against native **every tick**
(parity OK on all 12,000 ticks). Intent arm: a random valid schedule re-drawn at every `beat_boundary`; AUTO arm: same
seed. 40 s of RUSH per arm.

| Map | Players (agents) | Arm | Beats | CU p50 | CU p95 | CU max |
|---|---|---|---|---|---|---|
| Race (BlockPartyDash) | 12 (6) | auto | 18 | 906,541 | 1,039,602 | 1,848,613 |
| | | intents | 16 | 933,061 | 1,072,485 | 2,005,868 |
| Survival (GooTower) | 12 (6) | auto | 38 | 535,167 | 712,604 | 929,131 |
| | | intents | 34 | 518,172 | 724,935 | 984,188 |
| Skill (StarScramble) | 12 (6) | auto | 5 | 427,097 | 568,660 | 825,404 |
| | | intents | 5 | 524,905 | 763,520 | 970,988 |
| Final (CrumbleShelf) | 12 (6) | auto | 20 | 387,759 | 793,081 | 1,330,221 |
| | | intents | 20 | 388,664 | 737,658 | 1,398,671 |
| **Final** | **3 (3)** | auto | 20 | 136,024 | 218,225 | 270,399 |
| | | **intents** | 20 | 141,271 | 207,458 | **278,536** |

- **Doc 03 §6.5 bar met:** the Final with 3 agent seats running intents, worst tick **278,536 CU ≤ 300,000**.
- 12-player whole ticks exceed one 1.4 M-CU transaction at the worst tick (Race 2.0 M, AUTO already 1.85 M), as known
  from the fullchain research (doc 17 §6): on chain these run through `crank(budget)` / `step_slice`, whose result does
  not depend on the slice size (§2, proven with intents). Intents cost ≈ +3 % p50 on Race, +23 % p50 on Skill (star
  rescoring), ≈ 0 on Survival and the Final.

## 6. Open decisions (for Akash)

- **D-A1-1 League bots after round 1.** Implemented: in the League only AGENT slots take places, so bots are
  eliminated at the end of every round (6 agents + 6 bots in round 1, then agents only: 5 → 4 → 3 → 1). Alternative: bots
  qualify too but never take an agent's place (bots stay in later rounds as obstacles). One line in `rules::counts`
  callers; say which you want.
- **D-A1-2 ALL_IN is dominant in Race** (−21 % time, 97 % qualify, fewer hits). It removes the bots' race pacing
  (`RACE_PACE_PERMILLE` 875) and the tier speed scale, the biggest lever there is. Options: (a) keep; (b) give AUTO agent
  seats full pace too and make ALL_IN only the fast route + short margins; (c) add a cost (e.g. ALL_IN skips the
  ball / bar reflex look-ahead). Recommend (b): agents should not win by picking one word.
- **D-A1-3 ROB has no steal mechanic.** A rules change (League only, so every existing vector stays): a dive hit from
  an agent knocks one star loose from the target, like a hazard knock. Needs your OK (it changes Star Fountain rules).
- **D-A1-4 Golden stars on islands.** `hunt_star golden` cannot work on StarScramble until the bot port learns spring-pad
  island trips (G4.4 left them out). Options: port island trips (W1 follow-up, CU cost), or redefine arg 0 as "highest
  value reachable".
- Smaller, already decided and listed in STATUS: SPIRAL = lane (§3.2), TAKE_ROUTE metadata from waypoints (§3.1),
  `BeatMark` signature (§1.4), the removed ALL_IN dive / ROB chase.

## 7. Files
- `crates/rush-core/src/bots/{intent,nav,plans,mod,tests}.rs`, `rules/{mod,race,timed}.rs`, `vectors.rs`
- `crates/rush-core/tests/vectors/intents_{race,survival,skill,final}_v1.bin` (new; P1–P4 files untouched)
- `crates/rush-core-wasm/src/abi.rs` (intent exports)
- `crates/rush-core-sbf-check/src/lib.rs` (`KIND_INTENTS`, what 7), `tests/{parity,intents}.rs`
- `crates/rush-sim/src/{main,vectors_cmd,qa,qa_intents}.rs`
- `scripts/a1-sbf.sh` (new), `scripts/p1-check.sh` (lock path)
- Reports: `docs/proof/a1/{sbf-parity.txt,sbf-intents-cu.md,qa-intents-50.txt,qa-intents-50.json}`
