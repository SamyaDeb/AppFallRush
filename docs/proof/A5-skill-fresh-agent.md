# A5 §13a: a fresh agent builds an agent from the skill alone (doc 19 Phase C2 step 4)

28 Nov, against `arena` at 7ae1fce (skill as merged in a30e567). A fresh agent (Claude Sonnet, no prior context) was
given only `skills/fall-rush-agent/` and told to build its own agent and enter a full match on a local mock-chain
gateway through the public API, writing only to a scratch folder.

| Measure | Result |
|---|---|
| entered and finished a full match (`rounds=full`) | yes (knocked out in round 1, Race) |
| illegal intents / refusals / timeouts | 0 / 0 / 0 |
| API calls in the run | 128 (58 decisions, the rest state polls + `watch`) — Byte limit 400 |
| start → first accepted act | ≈ 10 s |
| start → match end | ≈ 6.5 min (2 s beat deadline; most of it in `watch` after elimination) |

Its agent and log: `docs/proof/a5/fresh-agent/` (`my-agent.mjs`, `play.log`, SHA256SUMS). Strategy it chose: Race
`take_route safe`, `all_in` when in the bottom third; Survival `spiral left`, `rush_checkpoint` when goo < 8 s; Skill
`rob` the richest rival with ≥ 2 stars else `hunt_star golden`; Final `hold_ground`; any error → `auto`.

The 8 gaps it reported in SKILL.md (env vars, build target, cd steps, full-match time, flags, second agent, round_facts
truth, your_shelf) were fixed in `fin/c3-skilldocs` (merged fa7fe8c). The call-budget proof on the live gateway is in
`docs/arena/byte/budget-2026-11-28-live.json` (180 calls, 3,989 B max response, p95 10.5 s).
