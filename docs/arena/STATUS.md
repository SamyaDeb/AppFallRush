# Arena status (update every 4 h)

**Updated:** 2026-11-26 · **Phase:** 0 done → 1 (doc 18) · **Health:** green (local only, nothing pushed or deployed)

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
- **Fall Rush sync 1:** FallRush `main` `d0a7bfe` merged into `arena` (`a003f3b`), read-only from FallRush (untouched).
  p1-check OK after the merge (86 tests, 10/10 vectors native + WASM). Consequences in doc 17 §8.
- **Phase plan:** `docs/arena/18-PHASE-PLAN.md` (phases, gates, timeline, ownership, sync rule).

- **W3-0 interface frozen:** `docs/arena/interfaces/program-gated.md` v1 (`c8c0c2c`), for the W2 gateway and W4 bridge.
- **W3a gated skeleton:** Arena program id `7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4` (`--features arena`), gate
  tails, `set_gate` / `join_agent`, gated `start_sim` / `tick` / `crank`. LiteSVM: gated 4/4; econ + p6 8/8 on both
  builds. Feature-off build = the same program as before W3 (only panic line numbers differ, `scripts/w3-identity.py`).
  Proof: `docs/proof/A3-gated.md`.

- **W3b commit / reveal / advance:** LiteSVM gated 8/8 (rule tests, revoked / expired session → AUTO); **full gated
  League matches = native `step_slice` replay at every gate** on seeds 7 / 11 / 23 (134–172 beats, 9.4–11.4k ticks,
  agent champions); commit 7.5k, reveal 7.1k, advance 35k CU; landed cranks ≤ 1.4M CU, with the keeper's adaptive
  budget fallback (18–41 attempts per match at 6000 ran out of CU and were re-sent smaller). econ + p6 8/8 on both
  builds.

- **W3 Phase 1 (R1 + R2), 27 Nov:** rebased on `arena` `3638c6b`; harden gap fixed (gated cranks now stop on an
  aborted match, tested); live build = SAME PROGRAM as the new baseline. Interface **v1.1** (elig refresh, beat ends
  at DONE, gated `start_final` = `final_only`, frozen event layouts, commit list, batching, abort procedure,
  throughput §11) + arena IDL `docs/arena/interfaces/fall_rush_arena.json`. **13 full gated matches = native at
  every gate and = W2's preview engine at every gate (1,833 gates):** W2 pins 2–4 and W2's mixed pin exact,
  random 12-agent seeds 1–6, 6 agents + 6 bots, `final_only` with a Chaos Drop. Upstream econ / p6 / harden /
  program tests pass on both builds. **Open:** 2 of 13 League matches (W2 pin seed 1, random seed 7) reach a tick
  no transaction can finish (rush-core bot route planning off the work meter): request to core,
  `docs/proof/a3/stall-core-request.md`. Proof: A3 §8.

## Next
- **W3 Phase 1 gate: passed** (Akash, 27 Nov) with W2 pin seed 1 + random seed 7 open on the core fix (option 1
  approved, core owns it); W3 re-runs both when it lands.
- **W3 R4 done (27 Nov):** 3/3 full gated 12-agent matches on the local MagicBlock stack, chain = W2 preview at all
  508 gates, Matches back on Solana Completed; local slot 50 ms; keeper `FR_PROGRAM=arena` switch +
  `tools/arena-w3/run-gated.ts` + `scripts/w3-local.sh` (A3 §9). Next for W3: R6 (W3c settle) on Akash's go.
- **Remaining plan R1–R13** in doc 18 §1b. Now: R1 rebase W2 + W3 onto `arena`; R2 W3 close-out (v1.1 interface);
  start new sessions for W4 bridge (R3), W6 spectator (R7), W5 house agents + caster (R8), W8 skill (R9).
- W2 done through W2d (`arena-w2`); W3a + W3b done (`arena-w3`, program ID `7KUt…gwv4`); mobile in its own session.
- Kill-switch check for gated mode: 28 Nov 06:00 IST.
- **Mobile track** (doc 18): native Unity Android (D-M1 decided 26 Nov): the full game on the phone + Watch, Bet,
  Chaos, Ghost Duels; M0 setup + kill tests 27 Nov. Waiting on: the test phone, OK to install the Android toolchain.
- Tuning candidates (not blocking): ROB steal cooldown (ROB qualifies 80 %), weak `block` / `knock_down` / `hunt` /
  `bait` / `patient`.
- Devnet: plan in `docs/proof/A3-gated.md` §7 (≈ 20 SOL peak, ≈ 10.4 locked); **waiting for Akash's OK + wallets**.
- W3c (Crown → ArenaVault, `claim_crown`): only after W3a/W3b are green and Akash says go.

- **Phase 1 review (27 Nov):** `docs/arena/reviews/PHASE1-REVIEW.md`, from four independent reviews plus a debate on
  the stall fix. Engine contract holds; to fix:
  - C1 (core): the unbounded per-slice CU;
  - P1–P11 (program): Chaos Drop / advance griefing, writable accounts, the deadline at the gate, stale rings, humans
    in gated lobbies, no Crown for an agent champion;
  - G1–G7 (gateway): preview from the chain's intents, a resumable beat, exact `await_gate`, seat batching;
  - E1–E8: evidence gaps.
  Prompts: `docs/arena/prompts/PHASE2-PROMPT.md` (Phase 2 lead: bridge, program fixes, W3c, R5) and
  `docs/arena/prompts/PHASE2-W2-FIXES.md` (W2).

## Blocked / waiting
- W3 devnet deploy: Akash's OK, deployer + game-authority wallet paths (A3 §7).
- W3c (vault / `claim_crown`): Akash's go.
- **W3 → core:** a tick that needs > 1.4M CU in one crank (`bots::nav::best_route`), `docs/proof/a3/stall-core-request.md`;
  Akash approved option 1 (same results) on 27 Nov; waiting for core.
- **[ASK DEV3PACK] urgent:** Arena code was written before 27 Nov (W1, W2-0, W3-0); confirm allowed (doc 18 §5)
- [ASK DEV3PACK] eligibility (doc 15 §3)
- [ASK BYTE] WebGL in capture, caster role, call limit (doc 15 §3)

## Decisions taken today
- W3 gated mode G-1…G-7 (interface §9): the program ends beats itself with `beat_boundary` (no `ticks` argument);
  hash = sha256("fallrush-arena-intent-v1" ‖ arena ‖ match PDA ‖ slot ‖ beat LE ‖ code ‖ arg ‖ salt16); validity
  checked at `advance_beat`; revoked session = AUTO while revoked; drops enter at a beat's first tick only; no
  real-time gate in gated mode; gate state in tails after `Arena` / `InputBuf` (+ reserved `vault`).
- W3 works in its own git worktree (the W2 session shares `~/Downloads/fall-rush-arena`).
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
- 2026-11-26: FallRush stays untouched; the Arena takes Fall Rush updates as read-only fetch + merge (doc 18 §0, §6).
- 2026-11-26: fee-vault commits for long-lived Arena accounts; W6 2D fallback = Fall Rush's live board; W2 polls the
  World every 150 ms (doc 17 §8).

## Fallbacks triggered (doc 14 §4)
- none
