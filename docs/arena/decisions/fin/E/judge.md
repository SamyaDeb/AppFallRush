# Judge: E1 x E2

**Ruling: G-C + D-A behind measured gates, falling back to D-C.**

Weights: correctness x3, determinism x3, schedule x2, user value x2, reversibility x1.

| E1 | Corr | Det | Sched | Value | Rev | **Total** |
|---|---|---|---|---|---|---|
| G-A narrowed | 3 | 2 | 2 | 4 | 3 | **30** |
| G-B (dummy roster) | 4 | 5 | 4 | 3 | 4 | **45** |
| G-C | 4 | 5 | 4 | 3 | 5 | **46** |

| E2 | Corr | Det | Sched | Value | Rev | **Total** |
|---|---|---|---|---|---|---|
| D-A + go/no-go | 4 | 4 | 3 | 5 | 4 | **44** |
| D-B | 2 | 4 | 1 | 3 | 4 | **30** |
| D-C | 2 | 5 | 5 | 3 | 5 | **42** |

**How they interact.** Under G-B, `verify_segment` re-runs the human log on a fixed roster and needs no ghost bytes. G-A would need 66.8 KB per ghost on chain. D-B fails on chips: only fall_rush can `debit` a `ChipBalance` (econ.rs:232), and it is delegated as kind 6.

## Build plan

1. **Gate 0: Duel World probe (native, 1 h).**
   - Load the champion's pre-Final World (`pre_final`), with the human in the champion's slot.
   - All other seats are active, non-BOT and get no input (`None`, then NEUTRAL).
   - **Pass:** the Final runs until the human falls out or the timer ends. The result is the human's `out_tick` and shelf.
   - **Fail:** add a Duel end rule behind a World flag no match sets, with the full identity gate. If that misses its 2 h box, use D-C.
   - No per-duel salt: a new hazard seed breaks the comparison with the ghost.
2. **Gate 1: D-A stub (2 h, LiteSVM).** Build `duel.rs` (DuelEscrow as delegate kind 9, `submit_run`, `challenge_open`, `verify_segment`) and run one 300-tick segment.
   - .so growth at most 45 KB (at most 1,450,008 B).
   - A landed slice at budget 1000 uses at most 1.0M CU.
   - A segment takes at most 40 transactions, resends included.
   - The chain World equals the native World byte for byte.
   - **Fail:** retry once with a 150-tick segment, then use D-C.
3. **Gate 2: identity.** `w3-identity.py` passes. The 10 golden vectors, p2-identity and 24-match AUTO vs 6a27a18 are unchanged. New `duel_vectors` match on native, WASM, sBPF and ARM64. Any byte that moves is a stop.
4. **Gate 3: about hour 8.** LiteSVM runs open → submit → challenge → verify → settle, with chips paid out.
   - **Pass:** the Duel goes in the first Phase F deploy.
   - **Fail:** Phase F ships D-C, and D-A follows as a program upgrade.
5. **M4** renders GhostTrack v1 as non-colliding replays.

**Claim wording**
- **D-A:** "Optimistic: a bonded challenge re-runs a disputed 300-tick segment on-chain, against an authority-attested ghost result; unchallenged runs are checked by our keeper, not the program." "Physically valid" applies to the human run, for re-run segments only.
- **D-C:** "Replayable from the published log; verified by our relay." Escrow is gateway-held.
- **Settle off:** "Practice Duel: ghost replay, no settlement."
- **Always:** devnet chips. Call it a "race" and the ghost "a replay of a recorded run". Never say "proof of human", "trustless" or "cheat-proof".

**Conditions**
- **Code:**
  - Checkpoints are `sha256(to_bytes)` (at most 2048 B), never the FNV `hash()`.
  - cp[0] is built by the program, and the result is read from the last World.
  - The log must be on chain before the window closes, or the run is forfeit.
  - The bond is 0.01 SOL, with at most 2 open challenges.
  - One GhostSet per champion, authority-signed over `final_transcript`, `map_hash`, slot and ghost tick. Ghosts supplied by the opener are never trusted.
  - Dummy seats are never BOT. This keeps AUTO untouched and `best_route` out of the CU.
- **Test:** forged checkpoint, withheld log, bond spam, chip debit and credit.
- **Doc:**
  - The house keeper replays every staked duel; the 10-min window holds only while it runs.
  - The ghost result is attested, not proven.
  - G-A roadmap: separation only, a one-sided disc with `bump` pinned, and spawn, wall and lid vectors.

## Best surviving objection

**Objection (D-C):** D-A spends the 94,992 B margin that W3c and markets share.

**Answer:** Gate 1 caps growth at 45 KB. Gate 3 lets Phase F ship D-C without waiting. The program is upgradeable, so D-A can land later without invalidating any issued duel.

## Claims wrong in the code

1. **G-B rebuttal, "dummies fall to the same lids at tick-exact times".** No. `human_mask` marks every other seat as a bot, and `pf::BOT` seats run `bot_input` live against the human (world.rs:946). Non-BOT seats stand at spawn.
2. **G-B rebuttal, "the transcript records" the ghost tick.** `final_transcript` is a 32-byte hash. `Receipt` has `placements` and no ticks (state.rs:106-138).
3. **Red team G-B #1 and the G-B rebuttal.** The instant solo end comes from timed.rs `end_tick`, `count_in_play <= 1` in the Final mode during RUSH. It is not the ROUND_RESULT check at director.rs:458-461. Active dummies prevent it, because only a fall-out (RESPAWNING) knocks a seat out.
4. **D-A, "no bot brains".** True only with non-BOT dummies. A3 reports about 10-12k cranks per 12-bot match.
5. **D-B, "0.3M CU per slice".** A3 §5.3 shows 1,305,006 CU at budget 1000. "Base Solana, no ER" also contradicts the chips delegated as kind 6 (lib.rs:486).
6. **G-A rebuttal, "fixed disc in `separate`".** `separate` also calls `bump` when `cfg.bump_enabled`.

**Verified:** kinds 0-8, `debit` (econ.rs:232), FNV `hash()`, `WORLD_MAX_BYTES` 2048, `rush_core_sbf_check.so` 684,736 B.
