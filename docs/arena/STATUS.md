# Arena status (update every 4 h)

**Updated:** 2026-11-25 · **Slice:** pre-A (W1) · **Health:** green (W1 done locally, not committed to a remote)

## Done
- **W1 build confirmed on this machine** (M2 Air 8 GB): `cargo test -p rush-core --release` 76 + 2 ignored → now
  83 + 2 ignored; `vectors check` all OK; clippy `-D warnings` clean; float scan clean; `wasm32v1-none` builds.
- **W1 complete** (doc 03 + doc 17 §2–4): all 18 intents (Race / Survival / Skill added to the Final set),
  Rush League via `sf::AGENT = 1 << 5`, `beat_boundary` (+ `BeatMark`, `beat_max_ticks`), host API
  (`make_agent_seat`, `set_league`, `league_targets`), WASM exports (`rc_set_intent(s)`, `rc_intent`, `rc_set_league`,
  `rc_beat_max`).
- **AUTO identity:** all 6 golden vector files byte-identical; 24 full 12-bot director matches (whole tick and
  `step_slice`) identical to pre-Arena `6a27a18`.
- **Intent vectors** `intents_{race,survival,skill,final}_v1.bin`: native = WASM (Node) = sBPF (LiteSVM), all OK.
- `rush-sim qa --intents` (29 arms × 50 seeds, 4 maps), `rush-sim split-check --intents`, LiteSVM CU table.
- Proof: `docs/proof/A1-intents.md`.

## Next
- W3 / W2 order proposed (see the session reply); **waiting for Akash's OK** before starting either.

## Blocked / waiting
- [ASK DEV3PACK] eligibility (doc 15 §3)
- [ASK BYTE] WebGL in capture, caster role, call limit (doc 15 §3)
- Decisions D-A1-1…4 in `docs/proof/A1-intents.md` §6 (League bots after round 1, ALL_IN balance, ROB steal rule,
  golden stars on islands).

## Decisions taken today
- AR-02 as revised by doc 17: intents are inputs beside the World (unchanged).
- `SPIRAL` = left / right lane of the current floor (the code's Survival `section` is a floor, not a side).
- `TAKE_ROUTE` metadata derived from waypoints at runtime (the blob has none); no mapblob change.
- `beat_boundary` takes a `BeatMark` (beat start snapshot) instead of a bare start tick.
- League rule (provisional, D-A1-1): only AGENT slots take qualifying places; bots are eliminated at every round end.
- ALL_IN's straight-line dive and ROB's chase-and-dive were removed after QA showed them harmful.

## Fallbacks triggered (doc 14 §4)
- none
