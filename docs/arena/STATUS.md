# Arena status (update every 4 h)

**Updated:** 2026-11-28 · **Phase:** all branches merged into `arena`; next = doc 19 Phase A · **Health:** local only, nothing pushed or deployed

> **2026-11-28 merge:** `cp/r5` (with `arena-cp`), `cp/d2-bridge`, `cp/e-settle`, `w5/gateway-requests`, `arena-w5`,
> `arena-w6`, `arena-mobile` merged into `arena` (pre-merge tip: `backup/arena-pre-merge-20261128`). The sections below
> are each branch's own status, kept side by side by the merge; doc 19 Phase A step 4 rewrites them into one.
> **Remaining work, phase by phase: [`19-REMAINING-PLAN.md`](19-REMAINING-PLAN.md).**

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

## Critical-path session (items 1–8), lead: CP session · updated 2026-11-27 night
- Plan `docs/arena/prompts/CP-PLAN.md`; decisions `docs/arena/decisions/CP-DECISIONS.md` (CP-01…05 decided); branch `arena-cp`.
- Merged into `arena-cp`: gateway (G1–G7, C2, bridge-api v1.2, 63/63), bridge W4 (bridge-api v1.2, 42/42; contract
  10/12 over the emulator, 2 preview tests → R5). Interface drafts: program-gated.md v1.2 DRAFT, bridge-api.md v1.2.
- C1: bounded with identical results (≤ 0.5M CU per slice on the stall Worlds + adversarial fixtures); merging after
  two low-severity guards. Program P1–P8 / E1–E8 / W3c: in progress.
- Waiting on Akash: claim-key model (CP-02), custodial-seat disclosure (CP-03).
- **W6 spectator (27 Nov, `arena-w6`, local only, nothing hosted):** Step 0 + Step 1 done, Step 2 core done, Unity
  scene waiting on the heavy lock. **Akash: Byte shows the 3D match**; 2D is the in-page fallback.
  - Frame tools `tools/arena-frames/` (record / replay server / embed harness / identity check) and recordings from the
    mock-chain gateway snapshot (full 4-round League, Final, Chaos Final, synthetic reload + pending; gzip).
  - 2D page `web/app/src/pages/arena/` (own Vite entry): 29 tests + contract; 60 fps in a cross-origin iframe at 720p;
    CSP `frame-ancestors` enforced as a header; 5-min freeze → live in 0.5 s. Independent review: 3 medium bugs fixed.
  - C# core `Scripts/Arena/Core` (no engine refs, `UNITY_EDITOR || FALLRUSH_ARENA`): 71 tests outside Unity, zero-alloc
    parse; independent review: 3 bugs + 4 risks fixed. JS bridge + jslib + template; `ArenaBuild.WebGLSpectate`.
  - Main WebGL identity: source-level check OK (additions only, all FALLRUSH_ARENA-constrained).
  - Decisions `docs/arena/decisions/W6-DECISIONS.md`; requests to Track C (world_bytes on round_start / beat, real
    round_start tick, radio / market / chaos / crown on the stream) in `docs/proof/A6-spectator.md` §4.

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
- **Mobile track** (doc 18, branch `arena-mobile`): see "Mobile (A11)" below.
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

## W2 gateway (branch `arena-w2`, worktree `../fall-rush-arena-w2`)
- **2026-11-25 W2-0 frozen:** `services/arena-gateway` (own Cargo workspace, rush-core by path): StateView schema,
  frame stream, internal API, `ChainBridge` + `MockChain` built to `program-gated.md` v1. Proof: `docs/proof/A2-gateway.md`.
- **2026-11-25 rebased onto `arena` `f2b9f68`** (W1 D-A1-1…4); seed pins re-taken from `rush-sim split-check`
  (proof §5). **D-A1-1 done in the gateway:** all-agent roster default, seat fill policy `ARENA_SEAT_FILL=house`
  (flag), `ARENA_MIN_AGENTS` ≥ 4. Driver robust to either W3 fix of the two notes. 21 tests green, clippy clean.
- **2026-11-25 W2a done:** HTTP server (axum), Final-only world with house seats via the internal API, beat driver
  (10 s deadline, missing = AUTO), chain-exact preview, WebSocket frames with resume by beat, `/replay` (re-run =
  every streamed frame byte for byte), `/healthz`, `/metrics`. 23 tests green. Research on Byte, agent API shape,
  hosting and latency in proof §6–7.
- **2026-11-25 W2b done:** all 4 rounds + all-agent League through the server (182 beats verified), mode facts,
  saved state + restart (resumes to the same hashes, recovers a beat the log lacked), Chaos Drops in the preview
  (G-5), load test (8 matches × 25 spectators: 17 µs/tick preview + ≈ 7 µs per spectator-tick, 58 MB RSS; bandwidth
  binds before CPU). 26 tests green.
- **2026-11-25 W2c done:** Byte contract (`/v1/start` lobby / join / caster, `/v1/act`, `/v1/state`), caster seat
  (highlights, focus, sealed predictions, scoring), spec generator + committed spec documents (not uploaded), a
  recorded-mock Byte driving a full match through our spec, call pacing (out players 126–184 calls, caster 330;
  finalist ≈ 280 est.), every unknown Byte answer behind an `ARENA_BYTE_*` switch. 31 tests green.
- **2026-11-25 W2d done:** bridge job contract `schema/bridge-api.md` v1, `HttpBridge` client (idempotency keys,
  retries), reference bridge over the mock chain, pushed chain events → "✓ on Solana" ticker and run finish, a
  contract suite W4 can run against its bridge. W5 hooks checked (proof §12). 35 tests green.
- **Next:** per-IP rate limits, remaining round facts (routes,
  gaps, your_lid), a paced soak with the real bridge.
- **2026-11-26 rebased onto `arena` `3638c6b`** (Fall Rush sync 1; rush-core unchanged, no pin moved; full suite
  green). **World read by 150 ms polling** (rollup RPC `getMultipleAccounts` with `ARENA_ER_RPC_URL`, else the
  bridge's `/world`), never the subscription (doc 17 §8); `bridge-api.md` v1.1. 39 tests green.
- **2026-11-27 program-gated.md v1.1 adopted** (W3 `998bf93`): fresh `elig_mask` + beat ends at DONE are the
  default in the preview and the mock; §8 events decoded (IDL-checked; raw `ProgramData` logs accepted); pins
  unchanged (W3: pins 2–4 and the mixed pin equal on chain; seed 1 waits on the core stall fix). 42 tests green.
- **2026-11-26 decisions Q1–Q8 approved as recommended** (`docs/arena/decisions/W2-DECISIONS.md`).
- **Waiting:** core's result-identical fix for the > 1.4M-CU tick (seed 1 on chain), W3, W4 (bridge passing `tests/bridge_contract.rs`), Byte's answers (Akash sends the [ASK BYTE] list + the 800-call request), the hosting go-ahead (provider + region).
- **Notes for W3** (internal-api.md §4): `elig_mask` one beat stale; gated beats step after DONE. Either fix is fine
  for the gateway.
- **Decisions:** `docs/arena/decisions/W2-DECISIONS.md` (W2-D-01…38).
## W5 house agents + W7 house caster (branch `arena-w5`, 2026-11-27 23:xx IST)
- **Done:** Step 0 drift check (D1–D10, `docs/proof/A5-house-agents.md` §1); Step 1 runner + scripted brain; Step 2
  LLM brain (live smoke 48 calls ≈ $0.03: Haiku 5.5 p50 2.07 s / p95 2.6 s, Sonnet 5.5 p50 2.6 s / p95 3.9 s, caching
  on, 0 invalid); Step 3 house caster (rules + narration); Step 4 caps / metrics / Dockerfile; red team + independent
  review, all accepted findings fixed; 45 tests. Decisions W5-01…07 in `docs/arena/decisions/W5-DECISIONS.md`.
- **Measured:** scripted vs AUTO in-match A/B over 40 matches = no edge (0.525 share).
- **Waiting on Akash:** the LLM budget (cost table A5 §5) before the 20/40-match quality run, the narrated caster
  match, the live 20-trial injection test and the LLM load test; Claude-only vs a second provider; the quality-bar
  change (W5-07); the system-prompt size on the current tokenizer (D6).
- **Requests out:** R-1…R-7 (W5-DECISIONS.md) to Track C / core.
- **Update 2026-11-28 00:2x IST:** quality run cut short by the Anthropic account's own usage limit (17:52Z,
  "regain access 2026-12-01 00:00 UTC"): 12 clean matches; bars met where measurable (AUTO 0 %, p95 2.15 s, early-out
  0/60, injection 0/20); LLM-vs-AUTO not settled. Circuit breaker + uncharged 4xx added. `serve` mode verified end to
  end. **Blocked on Akash:** raise the Console usage limit, then `bash services/house-agents/finish-step5.sh` (≈ $3–4).
- **Update 2026-11-28 01:4x IST — real chain:** house agents now play on the real local chain (`services/house-agents/realchain/`:
  R5's localnet program build f746af6 + mb-stack + VRF + W4 bridge with the W3c shim + gateway ARENA_CHAIN=bridge, real
  LLM, real persona tiers). First real-chain match: 15.4 min, 0 P0, 556 LLM decisions, 16 late acts (2.9 %). Running in
  the background: `ab-series.sh 10` (LLM vs AUTO, 4 matches per batch, heavy-lock per batch, $15/day cap → pauses until
  the UTC day rolls), then the all-LLM batch with the narrated house caster. Results: `runs/realchain/*/m*.json`,
  `python3 analyze-quality.py <dir>`.
- **Update 2026-11-28 04:2x IST — W5 requests implemented** (asked by Akash): gateway branch **`w5/gateway-requests`**
  (worktree `~/Downloads/w5-gw-req`, commit `1993751`, off `cp/c-gateway` 442c147, **not merged**: Track C to review):
  R-2 SSE ids + `Last-Event-ID` resume + `phase: round` events; R-3/R-4/R-5 a service-token house-caster route
  (frames `by: HOUSE`, yields to a Byte caster active in the last 60 s) and a narration `line` on caster acts (public
  and internal), published in the `caster` frame; 65 gateway tests, clippy clean. House agents use them when present
  (fallback to the public caster role on older gateways); E2E on the branch build: 9/9 narration lines on stream.
  R-8 withdrawn (a W5 runner bug: catch-up acted for alive-but-not-live seats; fixed). R-9 root-caused: the local
  chain lacks the ephemeral SPL token program's rent pool → the post-match top-up blocked the next create; funded in
  W5's launcher; R5's `a4-r5.sh` needs the same line. Open (not W5 code): R-1 plan intent, R-6 contact event, R-7 odds.
  Honest-claims fix: the house caster never says "verified on Solana" on the mock or a local validator.
## Mobile (A11), updated 2026-11-28 (mobile session)
- **Done, emulator / Mac only (no phone yet):**
  - M0; review Steps 0–2 (MD-15…MD-19, each with a red-team round);
  - dev APK at d1ba14e: ARM64 parity 10/10 and the device checks on the emulator;
  - WebGL identity IDENTICAL.
- **Built, tests pending a Unity run (the heavy lock is busy):**
  - M2 Watch: phone feed + 2D live board (MD-20);
  - M3 Bet + Chaos: one approval, session-signed, Anchor-equal bytes (MD-21);
  - M4 stub stage: byte-exact ghost track, ghost replay, share (MD-22);
  - M5 size cuts (MD-23); demo shot list `docs/proof/A11-demo-shotlist.md`.
  - A red-team round on M2 / M3 found 15 issues, all fixed.
  - Pre-check outside Unity: compiles; 23/23 M2–M4 tests in a reflection runner.
- **Queued (one pipeline, under the lock):**
  1. EditMode;
  2. the dev APK;
  3. the device check;
  4. the M2 watch runs;
  5. the M3 crowd match (local stack);
  6. the N1 A/B (4 arms).
- **Blocked outside mobile:**
  - the Duel program (no owner);
  - rush-core ghost bodies (core, R10);
  - the League gateway's `snapshot` naming its chain arena (W6 / Track C);
  - W6's Arena C# merge.
- **Waiting on Akash:**
  - the phone (USB);
  - hosting the relay over wss;
  - the MWA identity domain (S8);
  - dApp Store / distribution.

