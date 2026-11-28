# E2 option D-A: Duel instructions inside fall_rush under `arena`

**Claim:** one program, one deploy, one set of ER accounts. A thin `duel.rs` behind `#[cfg(feature="arena")]`, the same pattern as gate.rs and vault.rs, reusing the sim re-run and the escrow code.

## Evidence
- **Gating.** `arena` is a Cargo feature (Cargo.toml `[features]`). gate.rs and vault.rs are cfg modules (lib.rs:32). Arena ix are appended on one line (lib.rs:842) so no live-build line moves. scripts/w3-identity.py compares .rodata and masked .text and passes only for the same program. duel.rs follows this exactly, so the feature-off build stays the same program.
- **Bounded re-run.** `world::step_slice` (world.rs:1064) takes a work budget and a `from` slot. `SLICE_WORK`=1000 (world.rs:1052), `CRANK_MAX_WORK`=6000 (sim.rs:286-291). `tick_with` already dispatches to a gated path (sim.rs:294). `verify_segment` is the same call over a loaded World.
- **Duel should be cheaper than the League.** A3 §8.5 traced the CU outliers (about 1.37M in one slice) to bot route planning (`bots::nav::best_route`). A Duel has one human plus kinematic ghosts, no bot brains. Landed League cranks cost 1.31-1.40M CU (A3 §5.3). Duel CU is unmeasured: measure at budget 1000 first, and keep the A3 resend ladder (6000, 4500, 2250, 1000).
- **ER and money.** `delegate_sim` already delegates ChipBalance (kind 6), SealedEscrow (7) and markets (4) (lib.rs:482-511). econ.rs moves chips into program-held vaults (econ.rs:1-9). p6.rs `SealedEscrow` is a stake PDA with forfeit paths. DuelEscrow is the same pattern, as a new delegate kind 9.
- **Size.** vault.rs is 347 lines, gate.rs 1,044. My estimate is duel.rs of about 400-500 lines, 25-45 KB sBPF, so 30-50% of the 94,992 B left (1,405,008 of 1,500,000). Estimated from line ratios, not built.

## Verification design
Full on-chain re-run for every staked duel (doc 10 §3 wording) is the strongest claim but costs about 12+ slice transactions per duel. I propose optimistic first with on-chain re-run on demand, and flag that this softens the doc.
1. `submit_run` posts `log_hash`, <= 9 checkpoint hashes (every 300 ticks) and the result. The ghost set is re-supplied and hashed against `ghost_set_hash`.
2. A challenge window of 10 min (same as the duel window).
3. `challenge(seg)` by anyone (relay WASM verifier, house keeper, a user), with a bond of 10% of the stake (min 1 chip, devnet chips only).
4. `verify_segment(duel, seg, budget)` re-runs 300 ticks from the previous checkpoint in `step_slice` chunks. A mismatch voids the run, pays the bond back plus a share of the stake. A match forfeits the bond to the runner.
5. `settle_duel` is permissionless after the window. A staked duel may also run the full chunked re-run in the demo.
Claim wording: "replayable and physically valid" only for what the program verified. Never "proof of human".

## Costs (estimates)
- **Hours:** 6-8 of the 8-12 h Phase E: duel.rs 3, escrow and delegate kind 1, LiteSVM tests 2, identity and size check 1.
- **Bytes:** 25-45 KB. **CU:** one segment slice bounded by the budget.

## Risks
- Margin is tight if ghost-set loading and checkpoint logic push duel.rs past about 60 KB.
- Ghost track storage: the opener must supply tracks, or no segment can start.
- E1 coupling: G-B makes the re-run trivial; G-A needs the moving-platform path inside the verifier.
- An unmeasured slice stall like A3 §8.5 needs the resend ladder, mandatory.

## Strongest objections
1. **"Separate program protects the live one."** The cfg gate plus w3-identity.py already proves sameness. D-B adds a second deploy, a second size budget, a second program id and ER delegation setup in the first devnet deploy.
2. **"Size is tight."** True. Mitigation: build duel.rs first, measure, and cut to D-C (relay-signed, settle off) if it exceeds about 60 KB. That fallback is reversible.
3. **"D-C is faster."** It is, but it fails "replayable only when the program verifies".
4. **"Full re-run is too costly."** Agreed, hence optimistic plus on-demand re-run.
