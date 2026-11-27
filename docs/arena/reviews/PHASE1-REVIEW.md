# Phase 1 review (2026-11-27): verified findings register

**Scope:** `arena` `1fab04c` (program + W3 evidence), `arena-w2` `6734964` (gateway). Four independent read-only
reviews (program security; chain-vs-gateway determinism; Phase 2 readiness; an evidence skeptic with a native timing
harness), then spot checks by the core session. **Verified** = re-checked in the code or files by the core session;
**reported** = a reviewer's code reading, to confirm with a test while fixing.

**Re-run by core on `1fab04c`:** `scripts/p1-check.sh` OK (86 tests, 10/10 vector files native + WASM);
`cargo test --release -p fall_rush` 22/22 with and without `--features arena`.

**Verdict:** the engine contract holds. Both sides use the same SHA-256, step only with `step_slice`, run the same
map-load and drop-ingest order, and the same G-3 / elig / AUTO rule on the gate World. Event byte layouts match.
Phase 1's LiteSVM and local-stack runs show chain = preview at every gate of the matches that finished. But:
- matches can stall forever (C1);
- the permissionless paths can be griefed (P1–P3, P8);
- the gateway driver has real divergence and liveness bugs (G1–G3);
- an all-agent match mints no Crown (P9);
- some evidence is overstated (E1–E8).

## Core (rush-core; owner: core session)
| ID | Sev | Finding | Status |
|---|---|---|---|
| C1 | **Critical** | **CU per `step_slice` is not bounded by construction.** In 2 of 13 full matches one bot's step needs > 1.4M CU even at budget 1000, so the match stops for good. Measured natively on `docs/proof/a3/stall/*.bin`:<br>• ~42–50 µs in `path_clear_ahead` for 96 `hazard_at` probes, metered at 12 work each (about 8× under-priced);<br>• ~17–19 µs of unmetered route planning (`best_route`, 1,607 `point()` reads), triggered by the Arena intents.<br>AUTO does the same probing (34–39 µs). `step_slice` checks the limit only before each player, so two probe-heavy bots can share one slice. The approved "option 1" (cheaper route planning, identical results) removes only the route part. Live-game exposure: plausible, not shown. | verified (harness: scratchpad `h/`) |
| C2 | Low | The program sets `w.intents` before `load_round`, the gateway after. Equal today (nothing in rush-core clears intents during a step or load); pin it with a test or align the order. | reported |

## Program (gated mode; owner: Phase 2 lead, ex-W3)
| ID | Sev | Finding | Status |
|---|---|---|---|
| P1 | High | Drops are ingested at a beat's first tick only if the optional DropQueue account is passed (`gate.rs:626-630`). A permissionless crank without it skips that beat's drops; buyers have paid; preview ≠ chain. | **verified** |
| P2 | High | `advance_beat` updates `drop_cut` only if the DropQueue is passed (`gate.rs:897-904`). A front-runner who always omits it freezes the Final's drops. | **verified** |
| P3 | High | A crank with the Match or EventLog account read-only skips `mirror_match` / events on the phase-change tick, for good (`gate.rs:541,674-688`, `sim.rs:546`). DONE never mirrored, so settle is blocked. | reported |
| P4 | Medium | The decision deadline is set at `advance_beat` (`gate.rs:921`), not at the gate. A long Skill beat (≤ 8 s of cranking) leaves little or nothing of the 10 s window, and a griefer can bundle crank-to-gate + advance to force everyone to AUTO. | **verified** |
| P5 | Medium | `open_lobby` clears intent rings only for the InputBufs passed (`lib.rs:535-548`). An old match's record can block a commit or be applied after the deadline. | reported |
| P6 | Low | After `abort_match` one more `advance_beat` is possible; commit / reveal still work after DONE. | reported |
| P7 | Low | `set_gate(REALTIME)` after `join_agent` keeps `agent_mask` / owners, which blocks humans from those slots until the next lobby. | reported |
| P8 | High | A human can join a free slot of a gated lobby. `join_lobby` refuses only agent slots (`lib.rs:556-558`), and the gated start only requires `agent_mask & human_mask == 0` (`gate.rs:464`). The chain then hashes the human's wallet into the roster and reads its inputs; the gateway assumes `bot:<slot>`, so the hash breaks every beat. | **verified** |
| P9 | High | No Crown for an agent champion: `finalize_match_action` mints only when the champion's slot is in `receipt.human_mask` (`lib.rs:794`). `mint_rewards` needs `wallets[slot]`. W3c must add an ArenaVault mint variant. | **verified** |
| P10 | Info | `arena` carries W1's rush-core (`VERSION = 3`). A live-program deploy from this repo would change bot behaviour and the core version. Never deploy the live ID from `fall-rush-arena` (doc 18 §0 already). | verified |
| P11 | Low (game) | The last revealer gets a free option (see the others' reveals, then reveal or withhold → AUTO); one silent seat holds every RUSH beat to the full window. Documented; consider in tuning. | reported |

## Gateway (owner: W2 session)
| ID | Sev | Finding | Status |
|---|---|---|---|
| G1 | High | The preview runs on the gateway's own `revealed` list, not the chain's `cur_intents` (`src/beat.rs:86-113`). A reveal that lands but whose response is lost means chain = intent, preview = AUTO: a P0 every time. Fix: apply `at_adv.cur_intents`; keep `sim.gate()` only as an assertion. | **verified** |
| G2 | High | The retry loop (`arena.rs:668-691`) re-runs `run_beat`, which can't resume: after the advance has landed, every retry hits `WrongBeat`, forever. A slow tick past the 180 s `await_gate` does the same. | reported |
| G3 | Medium | `await_gate` accepts any later beat (`rpc.rs:146`, `bridge.rs:200`), so a watchdog advance can cause a false P0. Require `beat + 1`. | reported |
| G4 | Low | The local decision window opens at the gate, but the chain deadline started at advance (see P4), so slow agents always play AUTO. | reported |
| G5 | Low | The core version is checked only at `await_gate`, after the preview; `create` and `restore` never check it. Hashes are compared as FNV-64 (raw bytes would be stricter). | reported |
| G6 | High (throughput) | Commits and reveals are sent one seat at a time, each awaited (`beat.rs:74-95`). The contract test expects a commit to land before its job returns. So the interface's batching (5 commits / 12 reveals per tx) can't happen, and a RUSH beat costs ~24 serial round trips. Needs concurrent seat jobs or a batch job (bridge-api v1.2). | **verified** |
| G7 | Medium | bridge-api gaps: no `Aborted` event (the gateway waits out its 180 s poll); `Settled` has no program event; `GatedStart.seed` comes from `Match.vrf_seed`; `BeatAdvanced.deadline_slot` is dropped; 60xx errors (`SessionInvalid`, `Unauthorized`, `SlotNotAlive`, `InvalidChampion`) are unmapped; `final_alive` mask → `[u8; 3]` is unspecified; stale "v1" references; arena-w2's copy of `program-gated.md` is stale (take `arena`'s). | reported |

## Evidence and tooling (owner: Phase 2 lead)
| ID | Finding | Status |
|---|---|---|
| E1 | A3 §8.4 says "13 matches, 1,833 gates". `preview-w3.txt` sums to **1,935** gates over 13 dumps, and the 13 are not the table's 13 rows. | **verified** |
| E2 | `docs/proof/a3/local/r4-local.log` is cited but not committed. | **verified** |
| E3 | The LiteSVM preview dumps (`programs/target/w3-preview/*.bin`) are not committed, so the preview result can't be re-run from the repo. | verified |
| E4 | "econ 8/8 with the Magic stand-in": the committed `upstream-w3.txt` shows **7/8** (`early_champion_refunds_unplayed_qualify` fails) on both builds, from an older build. | **verified** |
| E5 | `sbf-w3.txt` / `upstream-w3.txt` were run at `f36de01+dirty`, not tied to a commit. | reported |
| E6 | `scripts/w3-identity.py` can report SAME PROGRAM for a real change: any `stw [r10-off], imm` difference counts as a line number; any `.data.rel.ro` word after a small u64 is accepted; `.data`, `.bss`, relocations and headers aren't compared. Fix: build with `-Zlocation-detail=none` (or path / line remapping) and require byte identity. | reported |
| E7 | 2 of the "17 passes" (`heavy_slice_scan`, `stall_replay`) are no-ops without env vars. `gate_random_12_agent_league` runs seeds 1–6 only (seed 7 stalls). | **verified** (`gated.rs:1399-1401`) |
| E8 | `stall-core-request.md` says "AUTO 79 µs, heavier than the intent". Not reproducible: AUTO is 34–39 µs, the intents 50–56 µs, so the intents tip the stall. | verified (harness) |

## Docs (owner: whoever touches the file next; Phase 2 lead for the interface / A3)
- `program-gated.md`: commits per transaction are inconsistent (§5: 6 per tx, "4 tx per beat"; §11: 5 with a separate fee payer, "3 tx"). `run-gated.ts:4` says 6, while `:28` uses 5.
- A3 §7 is stale (`join_agent ×6`, the old buffer size); doc 06 §8's job list is obsolete (`commit_beat`, `round_record`, `BeatLog`, `join_lobby` for agents, `tick ×k`); doc 06 §2 / §7 assume a `callsign_hash` key and a claim key "registered at start" that no account holds.
- Commit-cap numbers disagree: `policy.ts:42 COMMIT_CAP = 10` vs `topup.ts:4` / `policy.ts:287` "charged from the 26th commit". Pick one source.
- Doc 18 §1 / §1b are stale after Phase 1.

## C1 debate (advocate vs red team), outcome
- **Agreed by both:** first ship identical-results speed-ups:
  - a per-section route-metrics cache in `collide::RouteTable` (valid within a tick: `Scene::reset` clears it);
  - exact culls in `hazard_at`: sweeper / mallet distance bounds before the trig, per-def bounding boxes for balls,
    y before x / z, incremental ball positions;
  - a per-`t60` pose memo shared by all bots in a tick.
  Every `spend` call keeps the same place, amount and order, so work, caps and slice boundaries stay bit-identical: no
  version gate, no new pins.
- **Plus a hard CI bound (both insist):** an sBPF test that fails the build if any `step_slice(SLICE_WORK)` crank
  exceeds about 1.0M CU, on the 3 stall Worlds plus an adversarial fixture (12 Arena bots glancing on the same tick,
  near-miss probes), and a meter-honesty check (CU ≤ ~130 × metered work + a fixed allowance).
- **Escalation (red team, accepted by the advocate):** if the bound can't be met, or a new map, ball count or bot tier
  needs it, switch to version-gated metering (`WORLD_VERSION_METER`):
  - charge `hazard_at` by the hazards examined;
  - charge route planning per waypoint;
  - check the limit before each bot brain and before the motor.
  The live game and the golden vectors keep the old path; the cost is new pins everywhere (needs Akash's OK).
- **Owner:** the core session, now. W3 / the Phase 2 lead re-runs W2 pin seed 1 and random seed 7 when it lands.
