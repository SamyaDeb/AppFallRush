# E1: the case for G-B / G-C (non-colliding ghosts now, colliding later)

**Position.** Ship G-B in Phase E. Keep G-A as a named, flagged follow-up (G-C). The Duel is a time/placement race against a replayed run. rush-core is untouched.

**1. rush-core stays frozen, so every hard constraint holds for free.**
- Surfaces are posed per tick from the hazard tables: `world.rs:565-659` fills `sc.platform_off[i]` and `SurfaceMotion` from `hazards::platform_center/platform_delta`. Capacity is fixed (`MAX_PLATFORMS`, `MAX_SURFACES`, imported at `world.rs:10`).
- A ghost that pushes players and cannot be pushed is not a platform. It needs a new body class, a per-tick track source, a push rule and a flag in the step order. None of that exists in `collide/` (capsule, obb, sweep, prism, grid).
- Each of those is a new place for AUTO identity (24 matches vs 6a27a18), the 10 golden vector files and native = WASM = sBPF = ARM64 to drift. Under G-B the risk is zero by construction.
- Doc 10 §3 itself marks the collision API as "[CHECK]". Its kill-test table (§5, line 69) already names "non-colliding ghosts" as the accepted fallback if the bump is not visible 3 of 5 runs.

**2. Verification gets simpler, and the claim stays honest.**
- With contact, the Duel state is a function of the human log plus every ghost track. The verifier must load and hash the tracks (~66.8 KB for one champion, per MD-22) and re-run the push physics. It must prove the track bytes match `ghost_set_hash`.
- Without contact, the human's run does not depend on the ghosts. The verifier re-simulates one input log (3-6 KB RLE, doc 10 §3) in `step_slice` chunks. The ghost only enters at settlement as a comparison of finish ticks or placement.
- That is the "replayable and physically valid" claim in its narrowest, most defensible form, and it needs no new CU analysis. The arena `.so` has 94,992 B of headroom (1,405,008 vs 1,500,000), and G-B adds no core code to it.

**3. What a Duel means without contact.** It is a ghost race, as in Trackmania or Mario Kart time trials. Outlast or out-time the champion's recorded Final on the same Lid Flip seed. The stake, escrow and winner logic are unchanged. The rule is "your verified finish tick or survival tick beats the ghost's". Ghosts are labelled "a replay of a recorded run" (MD-22 copy, `GhostTrack.cs:15-19`).

**4. The mobile side is already built for it.** `GhostTrack` v1 (`client-unity/.../Mobile/Duel/GhostTrack.cs`) has kinematic per-tick samples, byte-exact format, an id of sha256[0..32], `DuelScreen` replay and `fallrusharena://duel/<id>` links. It was explicitly specified as "non-colliding ghost replays" (`GhostTrack.cs:11`, MD-22 lines 416-428). G-B means M4 portrait Duel plays and settles on what exists. G-A would force a client-side contact model that must match core exactly.

**5. Schedule and judging.**
- Phase E is 8-12 h. Dropping ghost bodies (plan line 120) frees roughly a third of it for the Duel program, the ER step budget and vectors. That is the part judges will actually see settle.
- A shipped, settling, honestly labelled Duel beats a half-landed colliding one. The plan's own fallback is "non-colliding, settle off", which is the worse outcome G-B avoids.
- Byte and Mobile judges see replay, race, stake and on-chain settle. The bump is cosmetic next to that.
- Reversibility is high. G-A can later sit behind a flag that no existing match sets, and a track v2 can add a contact flag without breaking v1.

**Costs.** There is no shove drama, and the Duel feels less "arena". Ghosts can be walked through, so they cannot block or grief. Marketing must say "race", not "fight". "Ghost bump visible" in the §5 kill table is deferred.

**Strongest objections and answers.**
- *"Without collision it is just a leaderboard."* It differs in three ways: it is live against a replay on the same seed, it is staked and escrowed, and it is verified on chain. Collision adds spectacle, not meaning. Contact also lets the human be pushed out of position by a recording, which is arguably less fair.
- *"Spec §3 promises pushing ghosts."* The spec itself lists non-colliding ghosts as the fallback, and G-C keeps the promise after submission.
- *"G-A reuses the platform path, so it is cheap."* Platforms are tick-posed from hazard tables, while ghost tracks are runtime data loaded per Duel. That needs new storage, a bounded push resolver and new vectors on four targets, in the one crate where an identity slip is catastrophic.
- *"Deferring costs rework."* It does not, because the track format is already versioned and the Duel program only needs a ghost hash and a placement rule.

**Risks of G-B.** Judges may read it as underdelivering on doc 10. The mitigation is honest copy and a visible G-A roadmap item. A race outcome could be gamed by time only, which verification of the human's run closes.
