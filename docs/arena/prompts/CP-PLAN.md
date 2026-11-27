# CP-PLAN: critical path, items 1–8 (lead: critical-path session)

**Prompt:** `docs/arena/prompts/CRITICAL-PATH-PROMPT.md` (supersedes PHASE2-PROMPT, PHASE2-W2-FIXES, the core C1 brief).
**Started:** 2026-11-27 17:45 IST · **Integration branch:** `arena-cp` (worktree `~/Downloads/cp-integ`) → `arena` after
review. **Decisions log:** `docs/arena/decisions/CP-DECISIONS.md`.

## 1. Tracks, owners, branches

| Track | Item | Owner | Branch / worktree | Starts from | Closes | Gate |
|---|---|---|---|---|---|---|
| A core | 1 | subagent A | `cp/a-core` · `~/Downloads/cp-a-core` | `arena` 54ea903 | C1, E8, `rc_hazards` FFI | Step 1 identity proofs (vectors 10/10, intent vectors, AUTO 24/24, 13 Phase 1 pins + 508 local gates, native fuzz) + Step 2 sBPF bound: every `step_slice(SLICE_WORK)` ≤ 1.0M CU on 3 stall Worlds + adversarial fixture, meter-honesty check, in the check script |
| B program | 2 | subagent B | `cp/b-program` · `~/Downloads/cp-b-program` | `arena` + imported arena-p2 WIP (`918fbbb`, unverified) | P1–P8, P11, E1–E7, doc fixes, MOBILE N1 (LEAD=13), B1 (= P8) | each P-fix has a negative test; gated suite + upstream (econ, p6, harden) on both builds at a clean commit; strict identity E6 (rejects a changed u32); program-gated.md v1.2 + IDL |
| C gateway | 5 | subagent C | `cp/c-gateway` · `~/Downloads/cp-c-gateway` | `arena-w2` 6734964, rebased onto `arena` | G1–G7, C2 | full gateway suite green; new tests: lost reveal response, Transport error after advance, watchdog advance, slow gate; bridge-api v1.2 + `bridge_contract.rs` |
| D bridge | 3 | subagent D | `cp/d-bridge` · `~/Downloads/cp-d-bridge` | `arena` | W4 (R3) | `bridge_contract.rs` green against `tools/arena-bridge`; WAL / resume / batching / ladder / stuck verdict unit tests; later kill-resume on the stack (R5) |
| E settle | 4 | subagent B (after B), or E | on `cp/b-program` → `cp/e-settle` | B merged | P9, W3c | all-agent match settles: receipt, Crown in vault, claim ok, replay / wrong-domain / wrong-key refused, abort refunds; Magic Action CU; `.so` ≤ 1,500,000 B |
| F markets | 8 | subagent F | `cp/f-markets` | B + E merged | W9 crowd | markets.md published; Champion / Qualify / FinalWinner per Arena match; drops bought + applied at a beat boundary, telegraphed; refunds on abort / early end; drops cannot be suppressed |
| R5 | 6 | lead | `arena-cp` | A, B, C, D, E (F for markets) | R5 | 3/3 full 12-agent matches on the local stack, zero P0, settle + Crown, markets settle, ≥ 1 drop, kill-resume ×2, 2 parallel, timings. Proof A4 |
| Devnet | 7 | lead | `arena-cp` | R5 + Akash's OK | R11 | 5/5 settle, replay byte-exact, PROOF table. Proof A6 |

Interfaces published early (drafts first, then frozen with a changelog): `program-gated.md` v1.2 (B), `bridge-api.md`
v1.2 (C, agreed with D), `markets.md` (F, draft by B/F early for mobile M3), IDL `fall_rush_arena.json` (B).

## 2. Dependencies

```
A step1 ──► A step2 (sBPF bound, heavy) ──► re-run W2 pin seed 1 + random seed 7 on chain (B's suite)
B (P1–P8, v1.2) ──► E (W3c) ──► F (markets) ──┐
C (rebase, G1–G7, bridge-api v1.2) ──► D (contract suite against v1.2) ──► R5 ──► devnet plan ──► (OK) ──► devnet
```
A and B both touch `crates/rush-core-sbf-check/tests/`: A owns new files (`bound.rs`, fixtures), B owns `gated.rs`.

## 3. Heavy-job queue (one at a time, `scripts/heavy-lock.sh <label> -- <cmd>`, all sessions)

Heavy: `cargo build-sbf` / `anchor build`, LiteSVM suites, the local MagicBlock stack, long matches, AUTO-identity
24-match runs, Unity. Light (no lock, `CARGO_BUILD_JOBS=2`): `cargo test -p rush-core`, gateway incremental `cargo test`,
`tsc` / node unit tests. Order by critical path: (1) A's sBPF bound + B's build-sbf/gated suite, (2) C's full suite,
(3) D's contract run, (4) evidence re-runs, (5) nice-to-haves. Never hold the lock while idle; never kill others' jobs.
Disk: 12 GB free at start (below the 30 GB rule, not caused by this session: reported to Akash). Worktrees share build
caches via APFS clones; scratch targets are cleaned after each merge.

## 4. Merge order into `arena-cp`
1. B (program v1.2) — after independent review. 2. A Step 1 + Step 2 (identity-preserving). 3. C (gateway). 4. D
(bridge). 5. E (W3c). 6. F (markets). Each merge: reviewer agent on the diff + tests (not my conclusion), findings fixed
or justified, then the lead re-runs the gate tests. `arena-cp` → `arena` at each checkpoint.

## 5. Checkpoints (IST)
- **28 Nov 06:00:** A's bound proven (or escalation decided), B + C merged, D passes the contract suite.
- **28 Nov 12:00:** E + R5 (3/3 local, kill-resume, 2 parallel).
- **28 Nov 18:00:** F merged; devnet plan → Akash.
- **29 Nov 02:00:** 5/5 devnet matches settle, PROOF table.

## 6. Log
- 27 Nov 17:45: plan written; worktrees created; arena-p2's uncommitted work (913 lines, last edit 16:44) imported to
  `cp/b-program` as `918fbbb` (unverified). The heavy lock was held by the mobile session's local stack.
- 27 Nov evening: debates CP-01…CP-05 decided (judges + red teams; CP-02 claim key and CP-03 disclosure → Akash).
- Track C merged into `arena-cp` (`ce94e5f`): gateway G1–G7, C2, CP-04, bridge-api v1.2; review H1/M1–M6 fixed; 63/63
  re-run by the lead.
- Track D merged (`aa524b5`): bridge-api v1.2 bridge; review C1/H1–H4/M1–M5 fixed; 42/42 re-run by the lead; contract
  suite 10/12 over the emulator (2 preview tests need a stepping chain → R5).
- Track A: C1 bounded with identical results (max 499,662 CU / call, was 1,408,835; identity proofs pass; vectors 10/10
  re-run by the lead); review clean (2 low overflow guards + evidence gaps being closed) → merge next.
- Track B: P1–P8 + E + docs and W3c in progress (holds the heavy lock for W3c builds).
