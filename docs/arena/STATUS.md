# Arena status (one current file; update at every checkpoint)

**Updated:** 2026-11-28 (final autonomous session, checkpoint 1) · **Plan:** [`19-REMAINING-PLAN.md`](19-REMAINING-PLAN.md)
Phases A–I · **Decisions:** [`decisions/FIN-DECISIONS.md`](decisions/FIN-DECISIONS.md) · **Health:** local only,
nothing pushed, nothing deployed. The per-branch histories this file used to hold are in git (`git log -p -- docs/arena/STATUS.md`,
before 2026-11-28) and in the proof notes.

## Where each phase stands

| Phase | State | Evidence / next |
|---|---|---|
| **A** stabilise the merged base | **Gate met**: program suites at `d02e9df`, light suites at one commit, STATUS rewritten, 10 merged worktrees retired | `docs/proof/A7-merge.md` |
| **B** real R5 (local end-to-end) | G1 (house claim key) merged; bridge B1–B5 + harness + S1 + FIN-01 bridge side built (`fin/b-bridge`, 81/81), in review; sBPF frame warning closed (harmless, checked by `scripts/sbf-frame-check.sh`) | gate runs on the local MagicBlock stack after the bridge merges |
| **C** agents, caster, skill | C2 agent skill merged (`skills/fall-rush-agent`, 33 tests, harness = gateway preview); C1 waits on **[MANUAL M-4]** (LLM budget) | fresh-agent skill check; narrated all-agent match after B |
| **D** spectator | frames v1.1 gateway + 2D built (`fin/d-frames`), review fixes in; 3D Core v1.1 held on `fin/d-frames-3d` (FIN-02, needs Akash) | merge D; live R5 watch in 2D/3D; T1/T3/T5 |
| **E** ghosts + Duel | FIN-03: non-colliding ghosts + Duel in `fall_rush` behind measured gates; gate 0 failed (Final ends early), flagged Duel end rule approved (FIN-04), in progress (`fin/e-duel`) | gate 1 size/CU numbers in `docs/proof/A10-duels.md` |
| **F** devnet | not started; needs **[MANUAL M-5, M-6]** | `docs/proof/A6-devnet-plan.md` to finalise with the merged `.so` |
| **G** mobile | Step 0/1 fix list + queued Unity pipeline running (`fin/g-mobile`, emulator only) | phone steps need **[MANUAL M-8]** |
| **H** Byte live | not started; needs **[MANUAL M-12]**; H0: fallrush.fun defaults to remove (gateway `watch_url`, mobile, relay, nginx) | after F, C, D |
| **I** QA + submission | not started | last |

## Numbers on `arena` (Phase A)
- Program: `fall_rush.so` (live, feature off) 1,262,144 B, BYTE-IDENTICAL to the baseline; `fall_rush_arena.so`
  1,405,008 B (94,992 B under `--max-len 1,500,000`). Gated LiteSVM 38 passed (2 diagnostics ignored) + 4 W2 pin
  seeds; econ 8 / p6 4 / harden 1 on both builds; host 22 + 22; mutants: every fix caught; preview = chain over 15
  dumps, 2,271 gates. Commit `d02e9df` (`docs/proof/a7/p2/`).
- rush-core: 90 + 4 tests; vectors 10/10 native = WASM = sBPF (`p1-check --sbf`).
- Light suites (`scripts/light-suites.sh`): see `docs/proof/a7/light-suites.txt`.

## Open findings (by ID)
- Bridge: B1–B5, S1, harness, FIN-01 (a–c) — fixed on `fin/b-bridge`, in review. B5 residue: a landed
  `finalize_match_action` whose action fails reverts the undelegation; the bridge waits + alerts (ER/program behaviour).
- Gateway: R-1 (`plan` intent: docs); public `/v1/act` has no `beat` field (late acts guarded client-side only).
- Spectator: W6-04 highlight id + drama; per-frame `rx` bitsets; Unity radio label richText (3D branch).
- Mobile: MOBILE-REVIEW S1–S11, N1–N4, B1–B9 — being worked on `fin/g-mobile`.
- H0: fallrush.fun appears as a default host in our code (20 files; some are correct deny-lists) — sweep in Phase H prep.
- Phase 1 review P/G/E items: closed in Phase 2 (A4 §10, A3 W3c) except as listed above.

## Waiting on Akash
- **FIN-01 [AKASH]** house-seat claim key = one configured pubkey (CP-02 model A, "house champion, operator-claimed").
- **FIN-02 [AKASH]** may the W6 identity check accept edits to `.cs` inside FALLRUSH_ARENA / editor-only assemblies?
- M-3 decisions (CP-02, CP-03 wording, CP-07 refunds, W5-07), M-4 LLM budget, M-5/M-6 devnet wallets + SOL, M-7 server
  + domain, M-8 phone; [ASK DEV3PACK] pre-kickoff code; [ASK BYTE] WebGL capture / caster role / call limit.

## Fallbacks triggered (doc 14 §4)
- none (Phase E gate 0 failure handled inside FIN-03 by FIN-04; D-C stays the fallback)
