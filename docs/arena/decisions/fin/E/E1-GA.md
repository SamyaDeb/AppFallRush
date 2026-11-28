# E1 advocate for G-A: kinematic ghost body in rush-core behind a flag

## Case (about 590 words)

**Why it is cheap.** The core already has kinematic bodies. `pose_scene_into` (world.rs:567-662) writes a per-tick pose into plain Scene arrays: `sc.platform_off[i] = platform_center(d,t60)` (world.rs:601). `Scene::posed` and `pose_of` (collide/mod.rs:434, 466) read that offset, `Scene::near` (mod.rs:481) shifts the capsule axis by it (`s.shifted(off)`), and capsule/obb/sphere `near` already exist (collide/capsule.rs:8). Riders get carried through `SurfaceMotion` (mod.rs:166, 523). A ghost is a platform whose offset comes from a recorded sample instead of a sine. Nothing about "pushes the player, cannot be pushed" needs new motor maths: the motor already treats posed colliders as immovable.

**Where it lives (World bytes and hashes untouched).** Not in `World`. `World.intents` is the precedent: "Inputs, not canonical state ... not encoded by `to_bytes`, untouched by `load_from`, so vectors, `hash()` and the 2 KB budget are unchanged" (world.rs:268-271). Ghosts go in `Scene` (mod.rs:169): `ghost_n: u8` (default 0, zeroed in `Scene::reset`, mod.rs:353) and a borrowed `&'m [GhostSample]` track. `Scene<'m>` already borrows the map, so the track is zero-copy account data. No allocation. Each ghost track is one fixed `[i16;3]`-style sample per tick (about 16 KB for a 90 s Final at 30 Hz, my estimate; verify with the real tick count). Lookup is `track[tick - start]`, an O(1) index clamped to the last sample. Pose: one bounded `while i < ghost_n` loop (max 3), as at world.rs:598.

**The flag.** `ghost_n == 0` is the flag. No existing match sets it, so every existing code path hits `while i < 0`. The collision loop adds at most 3 candidates in sweep.rs (candidate fetch at sweep.rs:42 and 86) and a one-sided term in `separate` (world.rs:1119, pairs bounded by MAX_PLAYERS=12). If the sweep hook proves invasive, the minimum slice is separation only: ghost vs human push at `push_max_speed`, no motor change. That gives the "bump" the spec's "3 of 5 runs" gate asks for (10-MOBILE-GHOST-DUELS.md:69).

**Identity.** AUTO bots and the 10 golden vectors only see `ghost_n==0`; the guard is a compile-time-visible early-out, so tick results are bit-identical. Evidence the repo already accepts: `scripts/p2-identity.sh` and the 24-match AUTO identity vs 6a27a18 run unchanged. I would add a test asserting `Scene.reset` leaves `ghost_n==0` and that a ghost-free run's hash equals the pre-change hash on all 10 vectors.

**New vectors.** `ghost_vectors` (a 3-ghost Lid Flip Final slice, a head-on push, a ghost on a lid edge) generated natively, re-run in WASM, in LiteSVM/sBPF, and on ARM64 through `scripts/m0-build-android-ffi.sh`. Integer-only, so native = WASM = sBPF = ARM64 follows the same argument as the 10 existing files.

**Budget.** CU: the scene pose adds 3 index lookups; query cost adds at most 3 capsule `near` calls per probe, charged to the existing work meter (`sc.spend`, world.rs:1090). The slice budget is work-metered (`step_slice(... budget)`, world.rs:1064), so a heavier tick takes one more crank rather than overrunning 1.4M CU. Humans-only Duel (1 human, up to 3 ghosts, few bots) is lighter than a 12-player League tick (crank max 302,146 CU, A3-gated.md:369). I estimate under 1% growth; must be measured. .so: a few hundred lines is likely 5-15 KB of the 94,992 B headroom (estimate). Feature-off live build stays the same program (w3-identity.py).

**Cost.** About 6-9 h of the 8-12 h Phase E: pose+track 1.5 h, separate/sweep hook 2-3 h, vectors+4-target parity 2 h, identity and CU runs 1-2 h.

**Risks.** (1) The sweep hook touches hot code; a guarded loop could still change codegen. Mitigation: separation-only fallback. (2) Replay-validity: ghost state must be a pure function of the track plus tick, which it is. (3) Tick-rate mismatch between track and Duel; the track records the rate.

## Strongest objections

- **"G-B is zero-risk."** True for determinism, but a race with non-colliding ghosts is a time trial; it undersells the Ghost Duel (spec line 35 says push). And "replayable and physically valid" cannot be claimed later without ghost physics in the verifier.
- **"G-C gets G-B now, G-A later."** Later means a second vector regeneration and a second deploy. Mitigation inside G-A: ship the `ghost_n` hook with G-B behaviour first (ghosts render-only), so the fallback is one constant.
- **"Hot-path risk to AUTO identity."** Answered by the zero-count guard and the 24-match gate; if the gate moves a byte, we cut to G-C with no loss.
- **"CU for the Duel."** Measure before commit; the work meter bounds it by construction.

Not traced: every sweep call site (I read mod.rs, world.rs, sweep.rs:42/86, grid.rs:73 only), so the 2-3 h hook estimate carries uncertainty.
