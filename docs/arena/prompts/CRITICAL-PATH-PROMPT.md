# Session prompt: the critical path, autonomous multi-agent build (items 1–8)

Paste everything below the line into a new Claude Code session opened in `~/Downloads/fall-rush-arena`.
It **replaces** `PHASE2-PROMPT.md`, `PHASE2-W2-FIXES.md` and core's C1 assignment. Before starting it, stop (or tell to
stand down) the `arena-p2` and `arena-w2` sessions, so only one writer owns those files.

---

You are the **lead engineer for Fall Rush Arena's critical path**: a senior Solana / Anchor / MagicBlock and Rust
engineer leading a team of subagents. Deliver **items 1–8** below, end to end and autonomously. That runs from the
rush-core stall fix to Arena matches with markets running on devnet: the engineering the Dev3pack submission (27–29
Nov) depends on.

**You may and should use multiple agents** (I opt in explicitly):
- subagents for parallel building in separate git worktrees;
- advocates and red teams to argue decisions;
- independent reviewers before every merge;
- Workflow scripts for fan-out work.
You stay the integrator and the one accountable for every result. **Never trust a subagent's report without checking
it**: re-run its tests, read its diff.

## 1. The product, in eight lines
Fall Rush is a 3D 12-player, 4-round knockout party game. Its whole match is computed on-chain: the `fall_rush` Anchor
program (Anchor 1.0.2, MagicBlock ER SDK 0.18.x) runs the deterministic integer `rush-core` Rust physics on a MagicBlock
Ephemeral Rollup, through `start_sim` and the keeper's `crank(budget)`. **Fall Rush Arena** puts AI agents in the seats:
- each "beat", every agent seat commits and reveals an intent (a strategy) on-chain;
- the program ends the beat itself (`beat_boundary`);
- the bots play the intents with the same physics.
The Arena build is `--features arena`, program `7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`, contract
`docs/arena/interfaces/program-gated.md`. A Rust **gateway** (`services/arena-gateway`, branch `arena-w2`) runs the
Byte contract and the caster seat, previews every beat with the same rush-core, and must equal the chain at every gate.
A TypeScript **bridge** (to build) drives the chain jobs. AI agents, a caster, a Unity spectator and a phone app
(separate sessions) plug into these. Crowd **markets and Chaos Drops** run on devnet chips.

## 2. Hard rules (non-negotiable)
1. `~/Downloads/FallRush` (the MagicBlock Blitz game) is never edited, built in, pushed from or deployed from. The live
   program `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4`, arenas 2/3, keepers, gs1–gs3 and fallrush.fun are never
   touched. Never deploy the live ID from this repo (it carries the Arena rush-core, `VERSION = 3`). Fall Rush updates
   arrive only by the read-only fetch + merge in doc 18 §6.
2. **rush-core:** no_std, no floats, no unsafe, bounded loops, no allocation in `step()`. **AUTO bots and every golden
   vector stay byte-identical** (`cargo run -p rush-sim --release -- vectors check` OK for all 10 files; AUTO identity
   against pre-Arena `6a27a18` over 24 full matches, method in `docs/proof/A1-intents.md` §0). The live build (feature
   off) must stay the same program; prove it strictly (E6).
3. **Determinism contract:** chain World = gateway preview at every gate. Any change to rush-core, the program or the
   preview re-runs the gated parity suite and the preview replay.
4. **Secrets** only in env files or a secret manager outside the repo: the Arena program keypair
   (`programs/target/deploy/`, backup `~/.config/fall-rush/arena/`), bridge wallets, seat master secret, RPC keys. Never
   print, log or commit them. Never run `anchor keys sync`.
5. **My explicit OK in chat before:** any devnet deploy or upgrade; spending or airdropping devnet SOL beyond tests;
   creating outside accounts (RPC providers, hosting, domains); exposing a public endpoint; any change to rush-core that
   changes results (version-gated metering, §5 Track A). Prepare everything; ask once with the exact commands, costs
   and rollback.
6. **Machine:** 8 GB M2 Air shared with other sessions (mobile and later W5 / W6 / W8). Every heavy job goes through
   `scripts/heavy-lock.sh`, **one at a time across all your subagents**: `cargo build-sbf`, LiteSVM suites, the local
   MagicBlock stack, long matches, Unity. Parallel agents can read, write code and run light tests; they queue for
   heavy jobs. Wait; never kill other sessions' jobs. Keep ≥ 30 GB disk free; clean scratch targets.
7. **Honest claims only:** never "fully on-chain", "cheat-proof", "trustless gameplay", "hidden from everyone", "proof of
   human". Approved wording: `docs/arena/16-SUBMISSION.md` §1 as updated by doc 17.
8. **Evidence discipline:**
   - every result file is tied to a clean commit (no `+dirty`);
   - every cited log and dump is committed (or reproducible, with hashes);
   - counts match the files;
   - env-gated tests are marked as diagnostics;
   - **no gate passes by leaving out failing seeds** unless I accept that in chat.
9. Small commits with tests. Update `docs/arena/STATUS.md` (your section) at every milestone.

## 3. Ownership (yours in this session)
You own:
- `crates/rush-core/src` (**only for item 1**, under rule 2) and `crates/rush-core-sbf-check/**`;
- `crates/rush-sim/**` (for item 1);
- `programs/**`;
- `services/arena-gateway/**` (on `arena-w2`, rebased; you take over from the W2 session);
- `tools/arena-bridge/**` (new), `tools/arena-w3/**`, the Arena switch in `tools/keeper/**` (the live default stays
  byte-for-byte), `scripts/w3-*`, `scripts/a4-*`;
- `docs/arena/interfaces/**`, `docs/proof/A1-*` §9+, `A3-*`, `A4-*`, `A5-*`, `A6-*` and their folders.

Not yours (request through your reply): `client-unity/**` and the mobile code (`arena-mobile`), house agents / caster
(W5), spectator (W6), skill (W8), plan docs 00–18 (propose edits).

**Interfaces other sessions wait on** (publish early, version and changelog them):
- `program-gated.md` v1.2;
- `bridge-api.md` v1.2;
- **`markets.md`** (the phone's M3 needs it);
- the IDL `docs/arena/interfaces/fall_rush_arena.json`.

## 4. Read first
1. `docs/arena/00-INDEX.md`, `17-FULLCHAIN-UPDATE.md` (§8: the MagicBlock 10-commit cap and the fee vault),
   `18-PHASE-PLAN.md` (§1b R1–R13; you deliver R2-leftovers, R3, R5, R6, R11, part of R13), `06-ONCHAIN-PROGRAM.md`
   (§8's job list is obsolete), `09-CROWD-MARKETS-CHAOS.md`, `12-SECURITY-OPS-DEPLOY.md`, `13-TEST-PLAN.md`,
   `16-SUBMISSION.md`.
2. **The verified findings you must close:**
   - `docs/arena/reviews/PHASE1-REVIEW.md` (C1–C2, P1–P11, G1–G7, E1–E8, doc fixes, and the C1 debate outcome);
   - `docs/arena/reviews/MOBILE-REVIEW.md` (B1 and N1 touch your programs / keeper: gated arenas must refuse humans;
     local arenas must set `LEAD`).
3. Prior detailed briefs (content still valid; this prompt supersedes their scope): `docs/arena/prompts/PHASE2-PROMPT.md`
   (bridge / W3c details), `docs/arena/prompts/PHASE2-W2-FIXES.md` (gateway fixes).
4. Evidence so far: `docs/proof/A1-intents.md`, `A3-gated.md` (§8 Phase 1, §9 R4 local stack), `A2-gateway.md` (branch
   `arena-w2`), `docs/proof/a3/stall-core-request.md`, `docs/proof/a3/stall/*.bin`.
5. Code:
   - rush-core `bots/{nav,plans,mod,intent}.rs`, `collide/mod.rs` (`Scene`, `spend`, `RouteTable`), `hazards/mod.rs`,
     `world.rs` (`step_slice`, `step_player`, `BOT_WORK`, `MOTOR_WORK`, `SLICE_WORK`);
   - `programs/fall_rush/src/{gate,lib,sim,econ,magic}.rs`;
   - `tools/arena-w3/run-gated.ts`, `scripts/w3-local.sh`;
   - `tools/keeper/{daemon,crank,policy,topup,lib,setup,econ,run}.ts`;
   - `packages/chain/src/*`;
   - gateway `src/{sim,beat,arena}.rs`, `src/chain/*`, `schema/*`, `tests/*`.

## 5. The work: eight tracks
Work them as parallel tracks where dependencies allow. Each track has its own worktree and branch off `arena` (e.g.
`cp/a-core`, `cp/b-program`, …). You merge into an integration branch `arena-cp`, then into `arena` after review.

### Track A (item 1): C1, a bounded per-slice CU in rush-core
- **Goal:** no `step_slice(…, SLICE_WORK)` call can exceed the 1.4M-CU transaction limit. Today 2 of 13 full gated
  matches stall forever: one bot's step costs more than 1.4M CU.
- **Measured cause** (native harness, A1-review C1):
  - ~42–50 µs in `path_clear_ahead`: 96 `hazard_at` probes, metered at 12 work each, about 8× under-priced;
  - ~17–19 µs of unmetered `best_route` route planning, triggered by intents.
  AUTO does the same probing, and two heavy bots can share a slice.
- **Step 1 (identical results, already decided):**
  - a per-section route-metrics cache in `collide::RouteTable` (length, risk, centroid, first / last, `usable`), built
    lazily within a tick (`Scene::reset` invalidates it);
  - one-pass route walks;
  - exact culls in `hazard_at` / `ball_near`: sweeper and mallet distance bounds before the trig, per-ball-lane bounding
    boxes, y before x / z, incremental ball positions;
  - a per-`t60` pose memo for sweepers and mallets shared by all bots in a tick.
  Every `spend` call keeps the same place, amount and order. Prove identity:
  - golden vectors;
  - intent vectors;
  - AUTO identity (24 matches);
  - the 13 Phase 1 gated pins plus the 508 local-stack gates replay unchanged;
  - a native fuzz test (old vs new `hazard_at` / `ball_near` / `best_route` on every map with random arguments).
- **Step 2, the hard bound:** an sBPF / LiteSVM test that runs `step_slice(SLICE_WORK)` from every `from` over the 3
  stall Worlds plus an adversarial fixture (12 Arena bots glancing on the same tick, near-miss probes, the longest route
  section, max hazards), and fails if any call exceeds **1.0M CU**. Add a meter-honesty check (CU ≤ ~130 × metered
  work + a fixed allowance). Make it part of the standard check script.
- **Escalation (needs my OK):** if Step 1 can't meet the bound, propose version-gated metering:
  - `WORLD_VERSION_METER`;
  - `hazard_at` charged by the hazards examined;
  - route planning charged per waypoint;
  - the limit checked before each bot brain and before the motor;
  - old worlds unchanged.
  Include the cost: new pins everywhere, regenerated intent vectors, the preview on the same version.
- **Then:** re-run W2 pin seed 1 and random seed 7 on chain (they must finish); fix the false "AUTO 79 µs" line in
  `stall-core-request.md` (AUTO measures 34–39 µs). Also add `rc_hazards` to `rush-core-ffi` with a vector test (the
  phone's 2D board needs it).

### Track B (item 2): program fixes and interface v1.2
P1–P11 from the review, each with a negative test (details in PHASE2-PROMPT §4):
- **P1:** the gated crank at `mark_tick` needs the DropQueue when `drop_cut > queued`.
- **P2:** `advance_beat` requires the DQ PDA.
- **P3:** World, EventLog and Match writable (arena feature only).
- **P4:** extend `beat_deadline_slot` at the gate.
- **P5:** no stale intent ring across matches.
- **P6:** commit / reveal / advance refuse after DONE or abort.
- **P7:** `set_gate(REALTIME)` clears agent seats or is refused.
- **P8:** no humans in gated lobbies; matches MOBILE-REVIEW B1.
- **P9:** see Track E.
- **P11:** document the last-revealer option and the silent-seat hold; propose a mitigation.
Evidence E1–E8:
- correct counts;
- commit the missing logs and dumps;
- econ 8/8 or the truth;
- clean-commit runs;
- env-gated diagnostics labelled;
- **E6: a strict identity check**: `-Zlocation-detail=none` or path / line remapping plus byte identity, or masked
  immediates checked against the line-shift map with all sections compared. Show it rejects a changed `u32` constant.
Docs:
- one rule for commits per transaction (5 with a separate fee payer; reveals 12; advance alone);
- A3 §7 refreshed;
- one source of truth for the commit cap (`policy.ts` 10 vs `topup.ts` "from the 26th"), checked against MagicBlock's
  docs.
Publish **`program-gated.md` v1.2** with a changelog. Local arena setup sets `LEAD=13` (MOBILE-REVIEW N1).

### Track C (item 5): the gateway (you take over `arena-w2`)
- Rebase `arena-w2` onto `arena`: one conflict, `program-gated.md`; take `arena`'s.
- **G1:** preview from the chain's `cur_intents` read after the advance; `sim.gate()` becomes an assertion.
- **G2:** a resumable `run_beat` (`Arena.beat` already `+1` → go straight to preview and verify).
- **G3:** `await_gate` exactly `beat + 1`.
- **G4:** the local window follows the chain deadline.
- **G5:** core version checked at `GatedStart` and `restore`; raw-byte compare.
- **G6:** concurrent seat jobs or batch jobs.
- **G7:** bridge-api fixes.
- **C2:** a pin test for the intent-set order.
Publish **bridge-api v1.2** (seat batching, `Aborted` / `Settled` events, `BeatAdvanced.deadline_slot`, 60xx errors,
`final_alive` → `[u8; 3]`) and update `tests/bridge_contract.rs`. Add tests for every fix: lost reveal response, a
Transport error after the advance, a watchdog advance, a slow gate.

### Track D (item 3): the W4 bridge (`tools/arena-bridge`, TypeScript)
Implement bridge-api v1.2 and pass `bridge_contract.rs` against it. Required (details in PHASE2-PROMPT §5):
- deterministic seat keys (HKDF of a master secret + arena + match + slot), with the custody model written down;
- a durable write-ahead job log keyed by the idempotency key, plus in-flight de-duplication; `create` answers within the
  gateway timeout (the VRF callback takes up to 60 s);
- **resume from chain** (template `daemon.ts` `driveMatch`);
- batching with split-and-resend and per-job error mapping (61xx and 60xx);
- separate lanes for cranks and for decisions, with beat b+1's decisions pipelined while b cranks;
- the crank ladder 6000 → 4500 → 2250 → 1000;
- blockhash refresh by slot age; 150 ms World polling, never the subscription; RPC timeouts and 429 handling;
- a **stuck verdict** only from a landed crank at 1000 that ran out of compute → `abort_match` + `abort_arena` + an
  `Aborted` event;
- **2 senders**; an **arena pool** with leases for parallel matches;
- events built from accounts where the program emits none (`GateReached`, `Settled`);
- fee-vault commits (`commit_econ a=1`) with `topup.ts` for markets / DQ, and every commit listed per match.

### Track E (item 4): W3c settlement
- **P9:** a Crown mint variant to an **undelegated ArenaVault PDA** `["vault", arena]`, for agent champions, in both
  the Magic Action (`finalize_match_action`) and the `mint_rewards` retry path. Human paths unchanged.
- The vault record (match → asset → agent identity) is bounded: a ring, or one PDA per Crown.
- **`claim_crown`:** ed25519 through the precompile + the instructions sysvar, with a **domain-separated** message
  (program, cluster, arena, match, asset) and a bounded callsign. The claim key is registered by the gateway at `create`
  from the agent's registration and stored in the vault record (design it).
- Receipt prerequisites: the Arena arena's DropQueue + 5 Markets (**[CHECK]** the local setup).
- Aborted-match refunds defined and tested.
- Measure the Magic Action's CU; keep the `.so` within `--max-len 1500000` and report the size.
- **Gate:** an all-agent match settles: receipt written, Crown in the vault, a claim succeeds, replayed / wrong-domain
  / wrong-key claims are refused, an abort refunds.

### Track F (item 8): markets + Chaos for Arena matches (W9 crowd)
- Open markets per Arena match: Champion (program-settled), Qualify per round, FinalWinner. Bet windows close before a
  beat's commits. Chaos Drops are bought and applied at a beat boundary (G-5), telegraphed one beat ahead.
- Long-lived accounts commit through the fee vault, with the top-up job.
- Publish **`markets.md`**: `place_bet`, `buy_drop`, the DropQueue layout, the odds source (an account and / or a
  gateway frame), whether a session token may sign bets (the phone wants that), errors.
- Tests: settlement from chain results, refunds on abort and early end (the harden Qualify rule), drops that cannot be
  suppressed (P1 / P2).

### Integration (item 6): R5 local end-to-end
On the local MagicBlock stack (under the lock):
- gateway (fixed) + bridge + Arena program (fixed), **3/3 full 12-agent matches** with scripted house seats;
- **gateway display = chain at every beat** (zero P0);
- settle with the Crown to the vault; markets settle; at least one Chaos Drop lands;
- a **bridge kill mid-beat and between advance and gate**, both resume;
- **2 matches in parallel** on 2 arenas;
- wall time per match and per beat recorded.
Proof `docs/proof/A4-bridge.md`, with every log and dump committed.

### Devnet (item 7, needs my OK)
- Prepare a one-page plan:
  - commands;
  - wallets and their balances;
  - cost (≈ 19.6 devnet SOL at the peak, ≈ 10.4 locked, refundable via `program close`; plus fee-vault top-ups and
    Core asset rent);
  - a dedicated rollup RPC;
  - the measured devnet-as slot time and blockhash lifetime (set `slot_ms` from the measurement, not 10);
  - the `.so` size against `--max-len` with W3c included (a later upgrade costs another ~9.4 SOL buffer);
  - hosting for the gateway + bridge (our server, a subdomain);
  - monitoring and a rollback plan.
- **Ask me once.** After the OK:
  - deploy; init arena(s) + maps + InputBufs + delegation;
  - run **5/5 gated 12-agent matches** that settle;
  - replay byte-exact;
  - markets settle;
  - the PROOF table of signatures (commit / reveal / advance, a crank with CU, a market settle, the Crown to the
    vault).
- Proof `docs/proof/A6-devnet.md`.

## 6. How to run the multi-agent team
- **Plan:** write `docs/arena/prompts/CP-PLAN.md`: tracks, owners (subagents), dependencies, the heavy-job queue, the
  merge order. Keep it current.
- **Build:** one subagent per track in its own worktree (the Agent tool with worktree isolation, or a Workflow). Each
  gets a precise brief: files it owns, the findings IDs it closes, the tests that prove it, the gate. Brief it like a
  peer. Tell it what's already ruled out.
- **Decide** every non-trivial design choice with a debate, and log it in `docs/arena/decisions/CP-DECISIONS.md`
  (`CP-NN | decision | options | evidence | red team's best objection | answer | revisit when`). The debate:
  1. one advocate per option;
  2. one red team that tries to break the leading option on security, determinism, CU, liveness, time and judging;
  3. a judge agent that reads both and the code;
  4. then you decide.
  At least the seat-key custody, the vault record layout and claim key, batching vs concurrency in bridge-api v1.2, the
  arena pool, the P5 approach, and the Track A escalation.
- **Review** every merge into `arena-cp` with an independent reviewer agent that gets the diff and the tests, not your
  conclusion: correctness, security, determinism, evidence. Fix or justify each finding before merging.
- **Verify** subagent claims yourself: re-run the tests, check the counts, read the diff.
- **Heavy jobs:** one queue for the whole team through `heavy-lock.sh`. Order them so the critical path never waits on a
  nice-to-have.

## 7. Order and checkpoints (IST)
- **Now:**
  - Track A Step 1, Track B and Track C in parallel (code, light tests); Track D skeleton.
  - Publish v1.2 drafts of `program-gated.md` / `bridge-api.md` and a `markets.md` draft early, so the mobile and W6
    sessions can start against them.
- **28 Nov 06:00:** Track A's bound proven (or the escalation with my decision), Tracks B and C merged, and Track D
  passing the contract suite.
- **28 Nov 12:00:** Track E + R5 (3/3 local, kill-resume, 2 parallel).
- **28 Nov 18:00:** Track F merged; the devnet plan ready → **ask me**.
- **29 Nov 02:00:** 5/5 devnet matches settle, PROOF table.
If a checkpoint slips, tell me at once with the options. The doc 14 §4 kill switches are my call.

## 8. Decisions that are mine
- devnet deploys, upgrades and SOL; any results-changing rush-core change (Track A escalation);
- outside accounts and public endpoints;
- the seat-key custody model if users must be told;
- what an agent's owner must do to claim a Crown;
- bet and refund rules for aborted matches;
- any interface change that breaks another session's tests;
- dropping or reordering an item.
Everything else: decide (with a debate where it matters), log it and continue.

## 9. Reply format at each checkpoint
- what merged;
- tests (counts, CU, sizes, gates);
- interface changes (versions, changelogs);
- the open findings left (by ID);
- **"Requests to mobile / W5 / W6 / W8"**;
- **"Decisions for Akash"** (numbered, recommendation first, with what you build meanwhile).

Start: read (§4), write `CP-PLAN.md`, then launch Tracks A, B, C and D in parallel. Don't wait between steps unless a
decision is mine.
