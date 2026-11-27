# Request to the core session: a tick that no transaction can finish (W3, 2026-11-27)

**From:** W3 (gated mode, `arena-w3`). **To:** core (rush-core owner). rush-core is frozen for W3, so W3 changed
nothing in `crates/rush-core/src`. Whether to change rush-core is Akash's decision.

**Decision (Akash, 2026-11-27): approved — option 1** (cheaper route planning, identical results). Core owns the change;
W3 re-runs W2 pin seed 1 and random seed 7 on chain when it lands. Fallback if option 1 cannot bound the worst case:
option 2 with a World version gate (back to Akash for the new pins).

## What happens

In full gated League matches on LiteSVM (1.4M CU per transaction), some ticks cannot be finished by any crank:
the crank runs out of CU even at the lowest budget (1000 work, the rush-core minimum `SLICE_WORK`). The program
cannot split the tick further, so the match stops at that tick for good.

| match | stalled tick | phase / mode | slot | intent | that slot's `bot_input` (native) | work metered |
|---|---|---|---|---|---|---|
| W2 seed 1 (all agents) | 1,249 | ROUND_ACTIVE, RUSH, Race | 5 | PATIENT (4) | 51.5 µs (others < 1 µs) | 1,318 |
| random12 seed 7 | 1,408 | ROUND_ACTIVE, RUSH, Race | 2 | PATIENT (4) | 52.8 µs | 1,318 |
| mixed6 seed 11 (earlier schedule*) | 1,783 | ROUND_ACTIVE, RUSH, Race | 5 | TAKE_ROUTE 3 | 52.5 µs | 1,318 |

\* A test-schedule fix (an off-by-one in the random skip pick) changed mixed6's intents, and that match now finishes;
the saved World is still a valid repro. Frequency: **2 of 13** full League matches stall (W2 seed 1, random seed 7);
pins 2–4, random seeds 1–6, mixed6 and W2's mixed pin finish.

On chain (instrumented diagnostic build, not committed): the gated crank spends about 31k CU before
`step_slice`; the rest (about 1.37M CU) goes inside one `rush_core::world::step_slice(…, budget = 1000)` call.

## Where (native profile of the stalled World)

`bots::bot_input` → `bots::nav::best_route` → `nav::route_len` → `nav::waypoint_next`, `nav::hazard_at`,
`nav::usable`, `MapView::bot_word`, `hazards::Hazards::phase` (and the sweeper / platform / mallet / door / ball
lookups). The bot brain stops at `BOT_WORK` (1,200; the slot is at 1,318, so it was capped), but route planning
is CPU that the work meter does not count, so the cap does not bound it.

~~The same slot with other intents in the same World: AUTO 79 µs, TAKE_ROUTE 0–3 64–168 µs, ALL_IN 108 µs (all
heavy). The choice of intent is not what triggers it; the nav state is.~~

**Correction (Phase 2, review E8, 2026-11-27):** the AUTO figure above is wrong and was not reproducible. The
Phase 1 review's native harness measured AUTO at **34–39 µs** and the stalled ticks' intents at **50–56 µs** on the
same Worlds (`docs/proof/a3/stall/*.bin`; PHASE1-REVIEW.md C1). So the intent **does** tip these slices over the
limit: AUTO alone does the same `hazard_at` probing but stays under. The cause stays the one in C1 (per-slice CU not
bounded by construction: under-priced `hazard_at` probes plus unmetered route planning); the 79 µs line is withdrawn,
the TAKE_ROUTE / ALL_IN figures were not re-measured and should not be relied on either.

## Live game?

Not shown either way. A native scan (`heavy_slice_scan`, 12 seeds) found no bots-only slice above about 40 µs.
Agent seats (tier GOOD) reached 41–45 µs, and the stalls were about 52 µs. Native µs are only a rough guide to
CU: passing matches already have cranks at 1.397M CU (budget 6000) and 814k CU (budget 1000). The realtime path
calls the same `step_slice` with the same minimum budget, so a bots-only match that reached such a nav state
would stall the same way.

## Repro

- Worlds: `docs/proof/a3/stall/stall-<tick>.bin` = `World::to_bytes` at the start of the stalled tick (part 0),
  followed by the 12 intents (2 bytes each) that `advance_beat` applied for that beat.
- Native: `cd crates && W3_STALL=$PWD/../docs/proof/a3/stall/stall-1249.bin W3_SLOT=5 cargo test --release -p
  rush-core-sbf-check --test gated stall_replay -- --nocapture` (`W3_LOOP=60000` loops it for a profiler).
- On chain: `W3_PIN=1 cargo test --release -p rush-core-sbf-check --test gated w2_pins -- --nocapture`. It
  fails with "crank fails at the lowest budget (1000): tick 1248 …" and prints the per-piece native timings.

## Options (for Akash and core)

1. **(Recommended) Make route planning cheaper, same results.** For example, cache `route_len` / `best_route`
   per section within a tick, or stop re-walking waypoints per candidate route. No behaviour change: every pin
   (W2 seeds 1–4, live replays) stays the same, and W3 re-runs the gate.
2. **Put route planning on the work meter** (spend work per waypoint walked; past `BOT_WORK`, plan with what has
   been looked at, as the rest of the bot brain does). This bounds CU by construction. It changes bot behaviour
   where the cap hits, so it needs a World version gate (`WORLD_VERSION_CHAIN`-style) to keep the live game
   unchanged, and new W2 pins.
3. **W3 only, no rush-core change:** not possible. A single player's bot brain runs inside one call, so the
   program has nothing to split.

W3 asks for option 1 (or 2 if 1 cannot bound the worst case), plus a bound to assert in rush-core's own tests:
maximum CU of one `step_slice(budget = SLICE_WORK)` ≤ about 1.2M on the sBPF build.
