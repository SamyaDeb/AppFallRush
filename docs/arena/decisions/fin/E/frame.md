# FIN debates E: ghost bodies (E1) and the Duel program shape (E2)

Repo (read-only): /Users/samya/Downloads/fall-rush-arena, branch arena. Spec: docs/arena/10-*.md §3 (Ghost Duels),
docs/arena/decisions/MOBILE-DECISIONS.md MD-22 (GhostTrack v1 at the stub stage), docs/arena/19-REMAINING-PLAN.md Phase E,
docs/proof/A1-intents.md §0 (AUTO identity), crates/rush-core (collide/, world, step_slice, moving platforms),
programs/fall_rush (lib.rs, gate.rs, sim.rs; feature `arena`), docs/proof/A3-*.md (CU / .so size).

Hard constraints:
- rush-core: no_std, no floats, no unsafe, bounded loops, no allocation in step(). AUTO bots and all 10 golden vector
  files byte-identical; AUTO identity vs 6a27a18 over 24 matches unchanged. New behaviour only behind a flag no existing
  match sets. native = WASM = sBPF = ARM64 for every new vector.
- Program: feature-off live build must stay the SAME program (scripts/w3-identity.py); arena .so today 1,405,008 B,
  cap 1,500,000 B (94,992 B left); a crank / step slice must fit a transaction's CU (bounded ~0.5M per slice today).
- Money is devnet chips only. Honest claims: never "proof of human"; "replayable and physically valid" only when the
  program verifies. Fallback in the plan if the Duel does not settle in time: non-colliding ghosts, settle off, said so.
- Schedule: Phase E is ~8–12 h of work; mobile M4 (portrait Duel on the phone) depends on it; devnet (Phase F) wants
  the Duel in the first deploy if it is ready.

E1 question — ghost body physics contract. Options:
- G-A: kinematic ghost body in the World behind a flag (a per-tick position track, pushes players, cannot be pushed),
  ghost tracks loaded by the Duel only; collision via the moving-platform path.
- G-B: ghosts are non-colliding (render-only from GhostTrack v1); no rush-core change; a Duel is a time/placement race.
- G-C: defer ghosts in core; G-B now, G-A after submission.

E2 question — Duel program shape. Options:
- D-A: instructions inside fall_rush under the `arena` feature (open_duel / submit_run / verify_segment / challenge /
  settle_duel), reusing step_slice and the ER.
- D-B: a separate new program (fall_rush_duel) that links rush-core, own deploy, own size budget.
- D-C: optimistic only: a signed result from the relay/gateway, a challenge window, no on-chain re-run (re-run off-chain,
  disputes manual) — or defer the program entirely (settle off).
Sub-questions for E2: verification = full on-chain re-run in chunks for every staked duel, vs. optimistic with a
challenge window (who can challenge, how long, bond?), and the step budget per segment.

Scoring (judge): correctness/security x3, determinism x3, schedule fit x2, user value for Byte+Mobile judging x2,
reversibility x1.
