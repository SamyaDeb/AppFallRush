# A10: Ghost Duels (Phase E, FIN-03 D-A), gate measurements

Branch `fin/e-duel` from `arena` a30e567. Plan: `docs/arena/decisions/fin/E/judge.md`. Every number below was
measured at the commit named next to it, on a clean tree.

## Gate 0: Duel World probe (native): **FAIL**

Probe: `rush-sim duel-probe` (`crates/rush-sim/src/duel_probe.rs`, commit 8c220aa; no rush-core change). Raw output:
`docs/proof/a10/gate0-probe.txt` (measured at 8c220aa).

Method:
- Input: the 13 chain-recorded League matches in `docs/proof/a3/p2/dumps` (W3PV1, written by `gated.rs` `play`). One
  (`w2-seed2`) stops before the Final and is skipped. That leaves 12 matches: 10 full matches and 2 `start_final` dumps
  that share one seed.
- The pre-Final World is the chain World at the first gate with director round 4 (dir phase ROUND_INTRO). Every
  Final had 3 seats, all AGENT.
- The champion is the best-placed AGENT of the recorded Final. In all 12 matches the champion won and was never out,
  so the ghost result tick is the recorded Final end tick.
- Duel World: `pf::BOT` cleared on every seat, with AGENT and every other flag kept. So 3 seats are active at RUSH
  and none of them is BOT.
- The human sits in the champion's slot. The two dummies get `None` (the last command repeats, then NEUTRAL).
- Two human scripts: no input, and a fixed wander (stick plus jumps).
- Each run is stepped with `step_slice` at budget 1000. The test `duel_final_has_no_instant_end` checks that budget
  1000 and a one-shot tick give the same World, byte for byte.

Results (24 runs: 12 matches × 2 scripts):

| What | Measured |
|---|---|
| Instant end at RUSH (`count_in_play <= 1` on tick 1) | **none**: every Final ran 19.7–34.9 s of RUSH |
| Human out first, the Final then ran on or ended at the next fall | 20 of 24 runs |
| **Final ended with the human still in play, before the timer** | **4 of 24** (final-drop and final-nodrop with no input: end 963, 277 ticks before the ghost tick 1240; w2-seed4 with both scripts: end 8276, 44 ticks before the ghost tick 8320) |
| Standing dummies fell out (observed falls) | 19.7–32.7 s into RUSH |
| Ghost result tick (recorded Final end) | 32.8–120.0 s into RUSH (10 of 11 distinct matches > 35 s) |
| Timer | 120 s (3600 ticks) in every Final; no run reached it |

Why it fails: active, non-BOT dummies do prevent the instant solo end. But dummies that stand on Lid Flip fall when
their lid opens, and once the second dummy falls, timed.rs `count_in_play <= 1` ends the Final. A human who outlasts
both dummies is stopped at that fall (observed by 32.7 s at the latest). That is earlier than the champion's ghost
tick in 10 of 11 matches. So "outlast the champion" cannot be decided in this World. The probe saw it directly in
4 runs, and it would hit every good human.

The judge's fallback for a gate 0 fail is a Duel end rule behind a World flag that no match sets. That changes
rush-core, so per the AUTO identity rules this stops here for a lead decision. Gates 1–3 were not started.

## FIN-04: flagged Duel end rule (lead go-ahead after gate 0)

Rule (commit b7be5b6): `pf::DUEL` = bit 8 of `Player.flags` (an existing canonical byte; bits 1, 2, 4 used). With a
DUEL slot, timed.rs `end_tick`'s Final check is `!in_play(human)`; without one it is `count_in_play <= 1` as before.
`rules::timed::duel_slot` is a bounded 12-slot loop. No new float, alloc, unsafe or unbounded loop (the duel vector
case's `step_slice` loop is capped at 14 calls a tick; `p1-check.sh` float scan passes).

| Condition | Measured | Commit |
|---|---|---|
| (a) flag 0 in every existing World, bytes identical | 13 committed dumps (`docs/proof/a3/p2/dumps`): 1,948 gate Worlds, no DUEL bit, decode → encode byte-identical; the 15 `docs/proof/a7/p2/dumps` (via `DUEL_DUMPS`): 2,286 gate Worlds, same; 144 end Worlds of the 6 World-carrying vector files (world, drops, intents × 4; fx / collide / motor / hazard carry no World): no DUEL bit, digests unchanged. Tests `flag_zero::*` (rush-sim) | b7be5b6 |
| (c) `scripts/p1-check.sh` | OK: rush-core tests pass; clippy `-D warnings`; float scan; vectors 10/10 unchanged native (debug) and WASM; new `duel_final_v1.bin` native = WASM (`b1097e93d1863701`) | b7be5b6 |
| (e) duel vectors | `duel_final_v1.bin`: 24 cases, Lid Flip, 3–5 non-BOT seats, `step_slice` at 1000. 6 cases: every dummy falls first and the human plays on, the Final ends at the human's fall (test `duel_flag_final_ends_with_the_human`) | b7be5b6 |

Gate 0 rerun with the flag (`docs/proof/a10/gate0-probe-flag.txt`, measured at 384b109): **PASS, 24/24**. Every
Final ended exactly at the human's fall; none at the timer. The 4 former early ends now run on:
- final-drop / final-nodrop, no input: the dummies fell at 951 and 963 (the old end), the human at 1066.
- w2-seed4: the dummies fell at 8250 and 8276; the human ran on to 8287 (no input) and 8315 (wander).
Ghost ticks are unchanged (32.8–120 s into RUSH), so a human who outlasts the ghost is no longer cut off.

## Gate 1: D-A stub in LiteSVM: **FAIL on size**; CU, transactions and parity pass

Test: `crates/rush-core-sbf-check/tests/duel.rs` on the real arena `.so`.
- Ghost: the w2-seed3 champion (seed `03…`, Final seats 7, 8, 9, human in slot 9).
- Human script: stands, jumps every 120 ticks, nudges every 400.
- Run: 868 ticks after cp[0], 4 checkpoints, the human out at tick 868. Log: 114 B (19 runs).

| Measure | Bar | Stub 663afb8 (5 Anchor ix) | Gate 1 + 3 at 444ef4c (open_duel, set_ghost, duel_op) |
|---|---|---|---|
| arena `.so` | ≤ 1,450,008 B (baseline 1,405,008) | **1,454,064 B (+49,056; 4,056 over)** | **1,462,896 B (+57,888; 12,888 over)** |
| a landed slice at budget 1000 | ≤ 1.0M CU | 227,564 CU | 229,316 CU |
| max landed verify at budget 6000 | (the ladder top) | 964,840 CU, 0 resends | 966,547 CU, 0 resends |
| transactions for one 300-tick segment, ladder from 6000 | ≤ 40 | 33 (3 upload + challenge_open + 29 verify) | 33 |
| the same segment at budget 1000 only | — | 155 (151 verify) | 155 |
| chain World = native, segments 1 and 2 | byte for byte | equal (2,037 B) | equal |
| cp[0] built by the program = native | — | equal | equal |
| CU: open_duel / submit / challenge_open | — | 37,636 / 16,039 / 5,187 | 48,933 / 16,333 / 9,112 |

Notes:
- The 444ef4c numbers come from a build of the working tree whose content was then committed unchanged as 444ef4c.
- The 663afb8 numbers were built from the committed tree.
- Folding 4 Anchor instructions into one `duel_op` did not shrink the stub enough: gate 3 added about 8.8 KB on top of it.
- `.text` grew by 52,824 B.
- Size attribution: builds of the 444ef4c tree with one call removed each (measured on the working tree, then
  restored):
  - without the `verify` `step_slice` call: 1,462,552 B (−344);
  - without `start_final`: 1,462,560 B (−336);
  - without both `step_slice` and `load_round`: 1,462,448 B (−448).
  So rush-core code is not duplicated. The roughly 57 KB is the Duel code and Anchor's handling of it: 3
  instructions, two `init`s, the system-transfer CPI, zero-copy loaders, Clock and errors.
- A rebuild of a30e567's arena `.so` (to confirm the 1,405,008 B baseline from the main checkout's build) was still
  queued behind the shared heavy lock when this was written.
- Gate 2 and the p2-suites identity run were not run: gate 1 failed first.

Lead decision needed:
1. Raise the cap. Gate 1 + 3 needs about 58 KB, which leaves 37,104 B of the 94,992 B margin for W3c and markets.
2. A slimming pass, estimated at 10–15 KB: raw account creation instead of Anchor `init`, a raw transfer, raw
   GhostSet reads. Not measured.
3. D-C, as the judge planned for this case.

## Lead decisions (after gate 1)

**(A) FIN-04 behind rush-core feature `duel`** (commit 5931684).
- `duel_slot`, the timed.rs Final arm, `duel_case` and the `KIND_DUEL` dispatch are all `cfg(feature = "duel")`.
- The feature is off by default. `fall_rush` gets it only from `arena = ["rush-core/duel"]`; rush-sim, rush-core-wasm, rush-core-ffi and rush-core-sbf-check enable it.
- Every addition sits on an existing line or after the last non-test line of its file, so no line number of a live-compiled line changes.
- Measured at 5931684:
  - p1-check OK;
  - vectors 10/10 unchanged on native and WASM, and `duel_final_v1` native = WASM;
  - the flag-zero tests pass.
- AUTO 24/24 vs 6a27a18 was measured at b7be5b6 (`docs/proof/a10/auto-identity.txt`). It ran with the rule compiled in, so the rule is now only further from the live code.
- Live-build identity: see "Gate 2" below.

**(B) Slimming pass** (commit 4ebc5e5).
- One Anchor instruction `duel_op` now carries every step, GhostSet and open included.
- Accounts are created raw with `econ::create_pda`: no Anchor `init` and no extra Accounts structs.
- The bond is a single system transfer, and no error strings were added.
- Results:

| Measure | Bar | 4ebc5e5 |
|---|---|---|
| arena `.so` | ≤ 1,450,008 B | **1,447,256 B** (+42,248 over the a30e567 build of 1,405,008 B, rebuilt from git archive) |
| landed slice at budget 1000 | ≤ 1.0M CU | 235,372 CU |
| one segment, ladder from 6000 | ≤ 40 tx | 33 (max 972,801 CU, 0 resends) |
| chain World = native | byte for byte | equal at the segment's end (simulated post-state of the closing transaction), both segments |

- The `.so` above was built from the working tree whose program sources were then committed unchanged. Only the test file changed after the build.

**(C) Upload griefing fixed** (4ebc5e5).
- Every World upload goes to the uploader's own PDA `["dbuf", duel, uploader]`.
- SUBMIT closes the runner's buffer; the end of VERIFY closes the challenger's. The bond goes to the runner or back to the challenger, and the rent goes back to the challenger.
- Test `gate3_second_challenger_cannot_overwrite_the_first_buffer`: a second challenger writing the first challenger's buffer is refused (6117), and the first buffer stays byte-identical.

**(D) Delegate kind 9 test: not done.** The LiteSVM tests have no delegation-program fixture, and building the `#[delegate]` account list is not cheap. The code path (`duel::delegate_seeds` + `delegate_pda`) compiles but is untested.

## Gate 2: live build identity: **PASS** (commit 489bc19, clean)

`P2_STEPS="build identity" P2_DIR=docs/proof/a10/p2 bash scripts/p2-suites.sh` (`docs/proof/a10/p2/builds.txt`,
`identity.txt`):
- live `fall_rush.so` 1,262,144 B;
- arena `fall_rush_arena.so` **1,447,256 B** (52,744 B left of 1,500,000; 2,752 B under the 1,450,008 bar);
- p2-identity: live and localnet builds BYTE-IDENTICAL; reproducible; the self-test detects the changed constant.

How `scripts/p2-identity.sh` builds its baseline: when rush-core changed since the baseline commit (default
3638c6b), it builds the baseline from **HEAD's rush-core**, not the baseline commit's own:

```
CORE_SWAP=0; git -C "$ROOT" diff --quiet "$BASE" HEAD -- crates/rush-core || CORE_SWAP=1
  if [ "$1" = base ] && [ "$CORE_SWAP" = 1 ]; then
    rm -rf "$SRC/crates/rush-core"; git -C "$ROOT" archive HEAD crates/rush-core | tar -x -C "$SRC"
```

This run swapped: "baseline = 3638c6b's programs/ + HEAD's crates/rush-core". So it alone does not prove that the
rush-core change left the live program unchanged.

The direct proof is a copy of the script with the swap off (`CORE_SWAP=0`). The script prints "rush-core unchanged
since" whenever the swap is off; that header line in the report has been corrected by hand. It builds both trees from their own crates, baseline
a30e567 vs HEAD 4ebc5e5 (`docs/proof/a10/identity-a30e567-noswap.txt`):
- live build BYTE-IDENTICAL;
- localnet build BYTE-IDENTICAL;
- reproducible;
- self-test detects the change (2 bytes).

The live program at HEAD is byte for byte the a30e567 one, with the FIN-04 rule compiled out.

## What a Duel claims (judge wording, FIN-03)

- "Optimistic: a bonded challenge re-runs a disputed 300-tick segment on-chain, against an authority-attested ghost
  result; unchallenged runs are checked by our keeper, not the program." "Physically valid" applies to the human run,
  for re-run segments only.
- **The house keeper replays every staked duel; the 10-min window holds only while it runs.**
- **The ghost result is attested, not proven.** The GhostSet is written by the game authority; the program does not
  bind it to the champion's recorded Final (that would re-run the bots).
- Always devnet chips. Call it a "race" and the ghost "a replay of a recorded run". Never "proof of human",
  "trustless" or "cheat-proof".
- **G-A roadmap** (colliding ghosts, after submission): separation only, a one-sided disc with `bump` pinned, and
  spawn, wall and lid vectors.

## FIN-06 (review fixes), commit ead9b53

Measured on a build of the tree whose program and test sources were committed unchanged as ead9b53.
**Arena `.so` 1,449,040 B** (968 B under 1,450,008). LiteSVM `tests/duel.rs`: 9/9 pass.

1. **Challenge cap (blocker).**
   - `open_chal` counts only open challenges and drops when a VERIFY ends.
   - Each challenge's state (k, part, seg_done, log cursor) lives in the challenger's `dbuf`, so challenges run in parallel.
   - The runner cannot challenge his own run.
   - A completed VERIFY keeps `chal_end` at least now + 60 s.
   - Test `challenges_open_only_cap_parallel_and_forged_proof`:
     - the runner's self-challenge is refused;
     - two third-party challenges run open at once, with interleaved VERIFYs;
     - a third is refused while two are open;
     - after one resolves, a third party proves FORGED;
     - SETTLE pays it the stake, and both bonds come back at CLOSE.
   - It replaces `bond_spam_capped`.
2. **Money.**
   - OPEN debits the stake and locks an equal payout from the house pool. The pool is the ChipBalance of the game authority that wrote the GhostSet (authority-funded chips). OPEN is refused (`InsufficientChips`) when the pool cannot cover the payout.
   - SETTLE: WON pays stake + payout to the runner; LOST and FORFEIT pay both to the pool; FORGED pays the stake to the forger and the payout back to the pool.
   - Tests:
     - `settle_pays_from_the_house_pool`: WON 900 → 1100, pool 900; LOST: pool 1100; the window extension is checked here too;
     - `open_refused_when_the_pool_cannot_cover_the_payout`: a pool of 99 and an empty pool are refused; stake 0 works;
     - `withheld_log_forfeits`.
3. **Layering.**
   - On Solana: GHOST, PREPARE (an empty DuelEscrow), BUF_PREPARE (a World buffer, its 0.01 SOL bond paid in on Solana), then `delegate_sim` kinds 9 and 10 (any payer; the seeds are read from the account).
   - On the ER, with the ER clock: OPEN, WRITE_LOG, WRITE_WORLD, SUBMIT, CHALLENGE, VERIFY, SETTLE (chips are ER accounts), then UNDELEGATE (Magic commit + undelegate of the settled escrow, or of a buffer with no open challenge).
   - Back on Solana: CLOSE.
   - Bonds never move lamports on the ER. VERIFY records `bond_to`, and CLOSE pays it on Solana.
   - Tested the way econ.rs and gated.rs do it: one LiteSVM ledger, ER-view balances owned by the program, and the Magic stand-in at its id. UNDELEGATE reaches the Magic CPI.
   - `delegate_kinds_9_and_10_reach_the_delegation_cpi`: kinds 9 and 10 pass the program's checks and stop at the delegation program CPI, which is absent from LiteSVM. A non-Duel account is refused with 6117. The delegation itself is not executed in LiteSVM.
4. **CLOSE.** Settled escrow rent goes to the runner. A buffer's bond goes to `bond_to` and the rest to its owner. A buffer in an open challenge cannot be closed while the duel runs (test `buffers_are_private_and_reclaimable`).
5. **Docs.** The judge wording, the G-A roadmap and the no-swap header fix are in this file.
6. **Every segment of 3 logs** (`ladder_on_every_segment_of_three_logs`):
   - logs: seed 3 with scripts 0 and 1 (868 ticks), seed 4 with script 2 (837 ticks); 3 segments each, the last holding the human's fall and the Final's end;
   - each segment run once with the ladder and once at budget 1000 only.

| Measure | Worst |
|---|---|
| landed slice at budget 1000 | **286,501 CU** (a last segment); full segments 226–246k |
| tx per segment with the ladder | **34** (BUF_PREPARE + 3 uploads + CHALLENGE + 29 VERIFY), 0 resends |
| tx per segment at budget 1000 only | 157 |
| max landed VERIFY at budget 6000 | 1,211,639 CU (a last segment; under 1.4M, no resend) |
| chain World = native | byte for byte at every segment's end (18 segment runs) |

Also changed: a short log is no longer checked at SUBMIT. A challenge of a segment it does not cover proves FORGED.

## Runbook notes (FIN-06 review 2)

- **Keeper.** The keeper sends its last VERIFY and its own CHALLENGE in one transaction, so a challenge it needs
  is never left without the window it extends. It replays every staked duel; the 10-minute window holds only while
  it runs.
- **House pool.** The pool is the authority's hot ChipBalance. A dedicated `["duelpool"]` PDA is the follow-up.
- **Forfeited stake.** A FORGED run's stake goes to the forger. A forger with no ER chips account gets nothing, and
  the stake goes to the pool, so SETTLE never bricks.
- **Not done: the half-and-half split (review 2 item 2).** It would take forging profit away from a sock that races
  the keeper. It cost about 144 B and does not fit: the build is 1,449,912 B, 96 B under the bar. The keeper racing
  its own challenge (above) is the mitigation for now.
- **Delegation.** Only the escrow's runner (kind 9) or the buffer's owner (kind 10) can delegate it, so nobody can
  lock someone else's rent or bond behind a dead validator.
- **Unopened escrow.** A PREPARED escrow that was never opened can be undelegated and closed by its runner.
- **Zero-length log entries (keepers).** The CHALLENGE cursor counts a zero-length log entry as 0 ticks, while VERIFY
  consumes it as 1. Aligning them did not fit in the remaining bytes. Clients and keepers must never write a
  zero-length entry. A log that contains one desynchronises the re-run and is proved FORGED by any challenge after
  that entry, so a runner gains nothing by writing one.
- **Forger's chips on SETTLE.** SETTLE of a FORGED run requires the forger's chips PDA, writable. The stake goes to
  the pool only when that account is not a ChipBalance of this program on the ER. A read-only pass is refused
  (6117).
