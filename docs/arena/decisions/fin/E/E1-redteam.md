# E1 red team

## G-A (kinematic ghost in rush-core)
1. **Not "a platform with another offset" (major).** Platforms are map colliders found by broadphase (`posed`/`pose_of`, collide/mod.rs:434-466; `collider_aabb` pre-pass, sweep.rs:~85). A ghost has no map collider or grid cell, so it needs a new capsule-vs-capsule path. Neutralise: scope G-A to separation-only; drop the sweep hook.
2. **Candidate list (major).** `collect` truncates at MAX_CANDIDATES=64 (sweep.rs:16-35). Neutralise: test ghosts in a separate trailing loop; never touch `cands`/`ab`.
3. **AUTO identity (minor).** At `ghost_n==0` a trailing loop leaves `step_slice`/`separate` (world.rs:1064,1119) behaviour unchanged. Risks are structural: new `Scene` fields must be zeroed in `reset` (mod.rs:350) and `Scene::new` (mod.rs:272); never put ghosts in `World`/`to_bytes` (world.rs:268). Gate: 10 vectors, p2-identity, w3-identity, 24 matches.
4. **sBPF frame/CU (major, unmeasured).** Frames are 4 KB and already managed by hand (world.rs:300,913,1229; mod.rs:350). A slice field plus ghost pose inside `pose_scene_into` can overflow silently. Neutralise: separate `#[inline(never)]` fn; LiteSVM run on a 3-ghost slice before committing hours.
5. **Track size vs chain (blocker for on-chain verify).** MD-22: 66,800 B per champion (16 B/tick). Tx limit 1,232 B means ~60 upload txs per ghost; 3 ghosts ~200 KB, ~1.4 SOL rent, plus CU to index it. `ghost_set_hash` proves nothing until bytes are on chain. Neutralise: one ghost, delta-coded samples, or optimistic verify.
6. **"Pushes, cannot be pushed" undefined (major).** `separate` is symmetric, slot-ordered, capped at `push_max_speed/rate`, split half/half, applied by `motor::displace` (world.rs:1119-1186). Spawn overlap uses the `(i*37+j*11)` yaw fallback; no wall-pin rule. Neutralise: written contract plus vectors for spawn overlap, wall pin, lid edge.
7. **Ghost is lossy data (minor).** Track is quantised frames, not simulated; a ghost hovers over open lids. Acceptable, but say it.
8. **Hours (major).** 6-9 h claimed; four-target parity, sBPF fixes and bump tuning plausibly consume Phase E and starve the Duel program.

## G-B (non-colliding)
1. **Solo Final ends instantly (blocker, shared).** director.rs:459-461 ends the match when `alive<=1`; a lone human is champion at once. "Outlast the champion" needs a Duel end rule in rush-core, so "zero core change" is false. Neutralise: define the result as survival tick under a flagged solo rule, or race-to-checkpoint scoring.
2. **Placement comparison (major).** GhostTrack has no finish/survival field (GhostTrack.cs:17-19). Neutralise: `open_duel` stores the ghost's result from the original settled match; the program compares ticks only.
3. **Copying (major).** Ghosts are shared by public link and the same seed is the doc 10 default; a human can replay the ghost's path or inputs. Neutralise: per-duel VRF salt (doc 10 offers it), same-seed ghost used only as a pace reference; label "verified run", never skill.
4. **Honest claim (minor).** "Physically valid" applies to the human run only; say that.
5. **Judging (major).** Doc 10 §3 and the kill table feature push; without it the Duel reads as a leaderboard. Neutralise: copy as "race", roadmap item, demo on-chain settle. Doc 10 names non-colliding as its own fallback, which blunts this.
