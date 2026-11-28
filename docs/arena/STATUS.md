# Arena status (one current file; update at every checkpoint)

**Updated:** 2026-11-28 (final autonomous session, checkpoint 2) · **Plan:** [`19-REMAINING-PLAN.md`](19-REMAINING-PLAN.md)
Phases A–I · **Decisions:** [`decisions/FIN-DECISIONS.md`](decisions/FIN-DECISIONS.md) · **Health:** local only,
nothing pushed, nothing deployed. The per-branch histories this file used to hold are in git (`git log -p -- docs/arena/STATUS.md`,
before 2026-11-28) and in the proof notes.

## Where each phase stands

| Phase | State | Evidence / next |
|---|---|---|
| **A** stabilise the merged base | **Gate met**: program suites at `d02e9df`, light suites at one commit, STATUS rewritten, 10 merged worktrees retired | `docs/proof/A7-merge.md` |
| **B** real R5 (local end-to-end) | **Gate met**: 7 full 12-agent matches on the local MagicBlock stack, 1,320 gates equal, P0 0, Crowns to the ArenaVault (claimed), mid-beat + advance-gate kills resumed, 2 parallel | `docs/proof/A4-bridge.md` §11 |
| **C** agents, caster, skill | C2 skill merged; a fresh agent built an agent from the skill alone and finished a full local match (0 illegal intents, 128 calls); SKILL.md gaps fixed. C1 waits on **[MANUAL M-4]** | narrated all-agent match |
| **D** spectator | frames v1.1 + 2D merged; 3D Core v1.1 held on `fin/d-frames-3d` (FIN-02) | live R5 watch 2D/3D; T1/T3/T5; hosting needs M-7 |
| **E** ghosts + Duel | FIN-03..06: Duel in `fall_rush` behind gates; gates 0–3 pass (arena .so 1,449,040 B ≤ 1,450,008; 286,501 CU worst slice; 34 tx/segment; live build identical); review fixes (challenge cap, house pool, base/ER split) in; delegation-griefing fix in progress (`fin/e-duel`) | real delegate → ER → commit round trip not yet proven |
| **F** devnet | prep merged: plan with measured rent (fund ≈ 10.28 SOL, peak 9.27, locked 1.27, refundable 7.64), `scripts/a6-devnet.sh` dry-run + guarded `--execute`, bridge `ARENA_NET=devnet`, `infra/arena` | **[MANUAL M-5, M-6]** |
| **G** mobile | emulator pipeline merged (4 real bugs fixed; EditMode 175 → 181 on `fin/g2-mobile`); N1 A/B + M3 ran on the emulator, results being recorded | phone steps need **[MANUAL M-8]** |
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
