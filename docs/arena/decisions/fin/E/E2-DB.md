# E2 advocate: D-B, a separate program `fall_rush_duel` linking rush-core

**Thesis.** The Duel brings its own money path (chips escrow, a challenge game). Keep it out of a 1,405,008 B program with 94,992 B left and a "feature-off is the SAME program" invariant. The only shared piece is rush-core, already the authority.

**Evidence**
- `programs/Cargo.toml:2`: workspace `members = ["fall_rush"]`; a sibling member is mechanical. `programs/fall_rush/Cargo.toml` links `rush-core = { path = "../../crates/rush-core" }`; a second crate links it the same way, same profile (`Cargo.toml:6-20`).
- Size (estimate, to measure in hour 1). `crates/target/deploy/rush_core_sbf_check.so` (rush-core plus solana-program, no Anchor/ER SDK) is 684,736 B. A duel program is about 0.75-0.9 MB. The arena .so is 1,405,008 B against `--max-len 1500000` (`A6-devnet-plan.md:152`).
- Rent. The A6 figure (10.44 SOL for 1.5 MB) gives about 6.96e-6 SOL/B: about 6.3 SOL locked at max-len 900,000, peak about 12 SOL while the buffer lives (refunded).
- Reading the champion. `Match.receipt` (`state.rs:106-135`) holds `final_transcript`, `placements`, `map_hash`, `core_version`, `human_mask`. A second program may read fall_rush account data: check `owner == FALL_RUSH_ID`, discriminator, PDA seeds, then fixed offsets. No CPI, no fall_rush change. `vault::require_receipt` (`vault.rs:144`) is the WRITTEN-flag pattern. The 66.8 KB track (MD-22) is not an account today: the opener uploads it in chunks to a duel PDA, and `open_duel` checks its hash against the receipt. **[CHECK]** that `final_transcript` covers the input log; if not, add a log hash to the receipt.
- Money. A duel-escrow bug in D-A sits in the same binary as `claim_crown`/`mint_rewards`. In D-B the programs share no signer, so it cannot reach the Crown vault.

**Verification design.** Optimistic with a real re-run behind it. `submit_run(log_hash, checkpoints[<=9])` carries state hashes every 300 ticks. By default nothing runs on-chain: relay and WASM replay the 3-6 KB log (identical on all four targets). Anyone can `challenge(segment k)` with a bond (e.g. 5% of the stake). The program re-runs only that 300-tick segment from checkpoint k-1 with `step_slice` (about 0.3M CU per slice, `A3-gated.md` §5.3), in a few transactions. The loser forfeits. Window 10 min (doc 10 §3). Stakes above a threshold force a full re-run (about 30 slices) before settle. "Replayable and physically valid" is claimed only for re-run duels.

**Cost.** About 9-11 h: crate and entrypoint 1, state and escrow 2, chunked track upload 1, segment re-run 2-3, LiteSVM 2, M4 sync 1. CU per slice equals fall_rush's, as it is rush-core's code. Fallback (settle off) deletes one crate and touches nothing else.

**Risks.** (1) Anchor might push the .so toward 1 MB; use no ER SDK. The Duel is solo, 10 min, base Solana, so no ER delegation. (2) A second program id and deploy. (3) Receipt layout drift; pin offsets in a test.

**Objections**
1. *"D-A reuses everything."* D-B gets `step_slice` from rush-core too. D-A edits a 6,830-line crate that must keep `w3-identity.py` green, in 94,992 B; escrow plus challenge code probably exceeds that and forces a re-baselined cap and A6 SOL plan.
2. *"Two deploys."* The Duel is the piece likeliest to miss Phase F. D-B lets F ship without it; D-A holds F hostage.
3. *"Cross-program trust."* The read is owner- and PDA-checked; the Duel never writes fall_rush.
4. *"Reversibility."* A crate nothing depends on is the most reversible option.
