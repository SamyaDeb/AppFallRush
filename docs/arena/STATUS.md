# Arena status (update every 4 h)

**Updated:** 2026-11-25 · **Slice:** pre-A (W1) · **Health:** green (W1 done locally, not committed to a remote)

## Done
- **W1 build confirmed on this machine** (M2 Air 8 GB): `cargo test -p rush-core --release` 76 + 2 ignored → now
  86 + 2 ignored; `vectors check` all OK; clippy `-D warnings` clean; float scan clean; `wasm32v1-none` builds.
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
- W3 (program gated mode) and W2 (gateway) in new sessions from the prompts given 2026-11-25 (branch from the W1
  decisions commit on `arena`).
- Tuning candidates (not blocking): ROB steal cooldown (ROB qualifies 80 %), weak `block` / `knock_down` / `hunt` /
  `bait` / `patient`.

## Blocked / waiting
- [ASK DEV3PACK] eligibility (doc 15 §3)
- [ASK BYTE] WebGL in capture, caster role, call limit (doc 15 §3)

## Decisions taken today
- AR-02 as revised by doc 17: intents are inputs beside the World (unchanged).
- `SPIRAL` = left / right lane of the current floor (the code's Survival `section` is a floor, not a side).
- `TAKE_ROUTE` metadata derived from waypoints at runtime (the blob has none); no mapblob change.
- `beat_boundary` takes a `BeatMark` (beat start snapshot) instead of a bare start tick.
- D-A1-1: every seat is an agent (Arena default) → the normal ladder 12 → 8, 5, 3, 1; mixed rosters keep the League
  rule (only agents take places) and ladder 6 → 5, 4, 3, 1.
- D-A1-2 (b): agent seats are never race-paced; ALL_IN = fast route + short waits (no longer dominant: −4 % time).
- D-A1-3: League-only dive steal in Star Fountain (a diving agent knocks one star loose, ≤ 1/s per victim); ROB uses it.
- D-A1-4 (a): spring-pad island trips ported for `hunt_star golden` (AUTO unchanged); golden hunters +23 % score.
- ALL_IN's straight-line dive and ROB's chase-and-dive were removed after QA showed them harmful.

## Fallbacks triggered (doc 14 §4)
- none
