# Message for the W2 (gateway) session: Phase 2 fixes

Paste into the W2 session (worktree `~/Downloads/fall-rush-arena-w2`, branch `arena-w2`).

---

The Phase 1 review is in `docs/arena/reviews/PHASE1-REVIEW.md` (on `arena`). Read it first. The engine contract with
the chain holds: same SHA-256, `step_slice` only, the same map-load and drop order, the same G-3 / elig / AUTO rule,
and matching event layouts. The bugs are in the driver around it. Do these before the Phase 2 end-to-end run (R5):

1. **Rebase onto `arena`** (latest). One conflict: `docs/arena/interfaces/program-gated.md` (add/add). Take
   `arena`'s version: W3 / the Phase 2 lead owns it, and your copy is a stale "v1". Re-run the full suite.
2. **G1 (high):** preview from the chain's applied intents. After `advance`, read the chain's `cur_intents` (you
   already read `at_adv` in `src/beat.rs`) and `sim.set_records(at_adv.cur_intents)`. Keep `sim.gate(...)` only as an
   assertion: a difference means a lost response, so log it, not P0. Test: a reveal that lands but whose response is
   lost (a mock option) gives no P0.
3. **G2 (high):** make `run_beat` resumable. On a retry, read `Arena.beat`. If the advance has already landed
   (`beat + 1`), skip commit / reveal / advance and go straight to preview and verify, using the chain's `cur_intents`
   (as `restore` does). The `await_gate` timeout must never loop forever. Test: a Transport error after advance.
4. **G3 (medium):** `await_gate` accepts exactly `beat + 1`; further ahead means a resync, not a P0.
5. **G4 (low):** close the local decision window at the chain's `beat_deadline_slot` minus a margin. After the
   program's P4 fix the deadline is extended at the gate: adapt when v1.2 lands.
6. **G5 (low):** refuse a core version ≠ 3 at `GatedStart` and in `restore`; compare raw World bytes (or keep FNV and
   also compare length plus a second hash).
7. **G6 (throughput):** commits and reveals for all seats in a beat run concurrently, or through a batch job. Agree
   bridge-api v1.2 with the Phase 2 lead: seat-level batching, the `Aborted` / `Settled` events,
   `BeatAdvanced.deadline_slot`, the 60xx error mapping, `final_alive` → `[u8; 3]`. Update `bridge_contract.rs` to
   match.
8. **G7:** fix the stale "v1" references in `bridge-api.md`.
9. **C2 (pin):** a test that intents set before vs after `load_round` give the same World (equal today; it protects
   against a future rush-core change).
10. Program fix **P8** (no humans in gated lobbies) removes the human-wallet roster divergence. Keep `bot:<slot>`.

Reply with test counts, the v1.2 proposal and "Requests to the Phase 2 lead / core".
