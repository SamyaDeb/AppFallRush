# E1 G-B rebuttal

**1. Solo Final ends instantly (blocker): partly conceded, neutralised with a condition.**
- Conceded: "zero core change" was claimed before I probed a one-player roster. director.rs:458-461 (ROUND_RESULT) sends `alive <= 1` to `enter_champion`, with `alive_count` at director.rs:250. A lone human is "last alive" the moment the roster exists. The claim stands only if the probe below passes.
- Refuted in part: that check fires at ROUND_RESULT, after `is_over` (rules/mod.rs:503, `round.phase == ENDED`). It does not cut a round short mid-play. The in-round clock and elimination logic are untouched by `alive_count`, so the open question is when the round reaches ENDED with one player. I have not traced that and will not assert it.
- Condition (no core change): the Duel does not use a solo roster. It uses the champion match's original roster, with the human in the champion's slot and the other slots as no-input dummies. That is an ordinary input log, so the rules, vectors and AUTO bots are unchanged. Dummies fall to the same lids at tick-exact times.
- Gate before any Phase E hours go to the Duel: a native probe with this roster, then LiteSVM. If the match still ends at once, G-B reverts to "race to checkpoint", scored by the human's tick. That needs no flagged solo rule.

**2. Placement comparison: concede and fix.** GhostTrack v1 has no result field. `open_duel` stores the ghost's survival or finish tick from the settled original match (the transcript already records it). The program compares one u32 against the verified human tick. Track bytes never go on chain, which also sidesteps the red team's G-A point 5 (66,800 B per ghost).

**3. Copying: concede, neutralise.** A public ghost on the same seed is a pace reference, not a solution. Condition: a fresh per-duel VRF salt for spawn offset and sweeper phase (doc 10 §3 offers exactly this), so the ghost's path is not replayable. The relay needs the salt known only at `open_duel`. Copy is "verified run", never skill and never "proof of human".

**4. Honest claim: concede.** "Replayable and physically valid" covers the human's input log only, once `verify_segment` re-runs it. The ghost is labelled "a replay of a recorded run" (MD-22), and I will state this in the Duel screen text.

**5. Judging: partly refuted, partly accepted.**
- Doc 10 §5 line 69 names non-colliding ghosts as its own fallback, and the plan's alternative is "settle off".
- Accepted: without contact it is less spectacular. Mitigation: a visible on-chain settle in the demo, copy that says "race", and G-A as a dated roadmap item. I withdraw any claim that the bump is cosmetic to every judge.

**Net.** G-B survives with two concrete conditions (dummy-roster probe before committing; per-duel salt) and one data change (stored ghost result). The red team's own G-A list (points 1, 2, 4, 5, 8) shows costs that G-B avoids.
