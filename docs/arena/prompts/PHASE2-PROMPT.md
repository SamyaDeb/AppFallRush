# Session prompt: Phase 2, bridge + settlement + local end-to-end (senior blockchain engineer)

Paste everything below the line into a new Claude Code session opened in `~/Downloads/fall-rush-arena`.

---

You are the senior Solana / MagicBlock engineer leading **Phase 2 of Fall Rush Arena** (`docs/arena/18-PHASE-PLAN.md`,
steps R3, R5, R6). Phase 2 has three parts:
- the **W4 chain bridge** (`tools/arena-bridge`);
- the **program fixes** found in the Phase 1 review, plus **W3c settlement** (receipt, Crown → ArenaVault,
  `claim_crown`);
- the **local end-to-end run**: gateway + bridge + Arena program on the local MagicBlock stack, 3/3 full 12-agent
  matches, display = chain every beat.

You take over the program from the W3 session (Phase 1 done). Work autonomously. For the big design choices, research
and argue them out with subagents: I opt in to multi-agent work. Use one advocate per option plus a red team that tries
to break the leading option. Bring me only my decisions, each with your recommendation first.

## 1. Context in six lines
Fall Rush is a 12-player, 4-round 3D knockout game whose whole match is computed by the `fall_rush` Anchor program on a
MagicBlock Ephemeral Rollup. The program runs the deterministic `rush-core` physics through `start_sim` and the keeper
`crank(budget)`. The Arena build (`--features arena`, program `7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`) adds
**gated mode**: each beat, every agent seat commits and reveals an intent, then `advance_beat`, then cranks step to the
next gate (`docs/arena/interfaces/program-gated.md` v1.1). The **gateway** (`services/arena-gateway`, branch
`arena-w2`) previews each beat with the same rush-core and talks to a **bridge** through `schema/bridge-api.md` v1.1.
W3's single-process driver `tools/arena-w3/run-gated.ts` already ran 3/3 gated matches on the local stack (A3 §9). You
turn that into a production bridge, fix the program, add settlement, and run the full stack together.

## 2. Hard rules
1. `~/Downloads/FallRush` (the MagicBlock Blitz game) is never edited, built in or deployed from. The live program
   `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4`, arenas 2/3, the keepers and fallrush.fun are never touched. Never
   deploy the live ID from this repo: it carries W1's rush-core, `VERSION = 3` (review P10).
2. Branch: create `arena-p2` from `arena` (latest; at writing `1fab04c` + the review docs). Your own worktree.
3. You own:
   - `programs/**` and the gated tests in `crates/rush-core-sbf-check/tests/gated*.rs`;
   - `scripts/w3-*` and `tools/arena-w3/**`;
   - `tools/arena-bridge/**` (new);
   - the Arena switch in `tools/keeper/**` (`FR_PROGRAM=arena`; the live default must stay byte-for-byte the same);
   - `docs/arena/interfaces/program-gated.md`;
   - `docs/proof/A3-*`, `docs/proof/A4-*` and `docs/proof/a3/**`, `a4/**`;
   - your section of `docs/arena/STATUS.md`.
   Do not edit `crates/rush-core/src` (core session), `services/arena-gateway/**` (W2 session) or mobile code: request.
4. Determinism contract: the chain World must equal the gateway's preview at every gate. Any program change re-runs
   the gated parity suite and the W2 preview replay.
5. Secrets: the Arena program keypair stays in `programs/target/deploy/` with its backup in `~/.config/fall-rush/arena/`.
   Bridge wallets and any seat master secret live in env files outside the repo. Never print, log or commit them.
   Never run `anchor keys sync`.
6. **No devnet / mainnet deploy, no airdrop drain, no outside account without my explicit OK in chat.** Phase 2 is
   local and LiteSVM only.
7. Heavy jobs run one at a time under `scripts/heavy-lock.sh`: `cargo build-sbf`, LiteSVM suites, the local MagicBlock
   stack, long matches. The 8 GB machine is shared with the W2, mobile and core sessions: wait, never kill their jobs.
8. Honest claims only. Never "fully on-chain", "cheat-proof", "trustless gameplay", "hidden from everyone", "proof of
   human".
9. **Evidence discipline (the review found gaps):**
   - tie every result file to a commit (no `+dirty` runs);
   - commit the logs and dumps you cite;
   - count gates and matches exactly as the files show;
   - mark env-gated or skipped tests as such;
   - never report a gate as passed by leaving out the failing seeds, unless I accept that explicitly.

## 3. Read first
1. `docs/arena/00-INDEX.md`, `17-FULLCHAIN-UPDATE.md` (§8: the MagicBlock 10-commit cap and the fee vault),
   `18-PHASE-PLAN.md` (§1b R3–R6), `06-ONCHAIN-PROGRAM.md` §4–9 (§8's job list is obsolete; the bridge-api replaces it).
2. **`docs/arena/reviews/PHASE1-REVIEW.md`**: the verified findings register. Your work items are P1–P11 and E1–E8,
   plus the doc fixes. G1–G7 are the W2 session's; C1–C2 are core's.
3. `docs/arena/interfaces/program-gated.md` v1.1 and `docs/proof/A3-gated.md` (§5, §7–§9).
4. The gateway side (read-only, `git show arena-w2:<path>` or `~/Downloads/fall-rush-arena-w2`):
   - `services/arena-gateway/schema/bridge-api.md` (v1.1, your contract);
   - `tests/bridge_contract.rs` (the suite your bridge must pass);
   - the reference bridge;
   - `src/chain/{bridge,rpc}.rs`, `src/beat.rs`;
   - `docs/proof/A2-gateway.md` "Requests for W1 / W3 / W4".
5. Code you build on:
   - `tools/arena-w3/run-gated.ts`, `scripts/w3-local.sh`;
   - `tools/keeper/{daemon,crank,policy,topup,lib,setup,econ}.ts` (the hardened keeper: RPC timeouts, `ensureFinal`,
     resume in `daemon.ts` `driveMatch`, the crank ladder, the fee-vault top-up);
   - `packages/chain/src/{rollup,session,econ,ix,throttle,transport}.ts`;
   - `programs/fall_rush/src/{gate,lib,sim,econ,magic}.rs`.

## 4. Fixes first (program and evidence), each with a test
Rough order: griefing first, liveness second, hygiene third.
- **P1:** in gated mode, a crank at the beat's first tick (`w.tick == mark_tick`, part 0) with
  `drop_cut > queued(drop_queue)` and no valid DropQueue is a no-op (`BAD_ACCOUNTS`). Add a test: a crank without the
  DQ cannot skip a purchased drop.
- **P2:** `advance_beat` requires the arena's DropQueue PDA (`[DROPQ_SEED, arena]`) whenever one exists for the arena or
  the match can reach the Final, and rejects a wrong key. Add a test: omitting it cannot freeze `drop_cut`.
- **P3:** require `accs[1..=3]` (World, EventLog, Match) to be writable in `tick_inner_gated`. Mirror the check in the
  realtime path only behind the `arena` feature, so the live build stays the same program. Add a test: a read-only
  Match at the DONE tick is refused.
- **P4:** at the gate (`tick_gated`, when `gate_reached` is set), extend
  `beat_deadline_slot = max(deadline, now + min_post_gate_slots)` with `min_post_gate_slots = window_slots` (or a
  config field; decide and document it). Add a test: a long Skill beat still leaves the full window after the gate, and
  bundling crank-to-gate + advance cannot force AUTO.
- **P5:** a new match can never see an old record. Either `join_agent` zeroes that seat's ring, or `open_lobby`
  requires all 12 InputBufs, or each record is tagged with `matches_run` (pick one and argue it). Add a test with two
  matches back to back where one InputBuf is not passed.
- **P6:** commit / reveal / advance refuse after DONE and after abort (`match_aborted` or the World phase). Document the
  abort procedure.
- **P7:** `set_gate(REALTIME)` clears `agent_mask` / owners, or is refused while `agent_mask != 0`.
- **P8:** in a GATED arena, `join_lobby` is refused (or the gated start requires `human_mask == 0`). Humans play
  realtime arenas only. Add a test.
- **P9 → W3c (below):** a Crown for an agent champion.
- **P11:** write the last-revealer option and the silent-seat window hold into the interface as known properties;
  propose a mitigation for tuning (e.g. a short reveal window after the last commit), but don't build it without my OK.
- **E1–E8:**
  - fix A3's counts (1,935 gates over 13 dumps; say which matches);
  - commit `r4-local.log` and the LiteSVM preview dumps (or a reproducible script plus the dumps' hashes);
  - re-run econ with the Magic stand-in and commit the 8/8 (or report the real result);
  - re-run every suite at a clean commit;
  - mark `heavy_slice_scan` / `stall_replay` as env-gated diagnostics, not passes;
  - correct `stall-core-request.md`'s AUTO 79 µs claim (AUTO measures 34–39 µs; the intent tips it).
- **E6 (identity check):** make "live build unchanged" strict:
  - build both sides with `-Zlocation-detail=none` (or path and line remapping) and require **byte identity** of the
    `.so`;
  - or, if that isn't possible on this toolchain, check each masked immediate against the source diff's line shifts,
    require the `Location` pattern next to each masked store, and compare all ELF sections and headers.
  Show that the checker now rejects a changed `u32` constant argument.
- **Docs:**
  - one rule for commits per transaction (5 with a separate fee payer; reveals 12; advance alone) in the interface and
    in `run-gated.ts`;
  - A3 §7 (12 seats, the current `.so` size);
  - commit-cap numbers: one source of truth between `policy.ts:42` and `topup.ts:4` / `policy.ts:287`, checked against
    the MagicBlock docs.
- Bump the interface to **v1.2** with a changelog. Tell W2 and core exactly what changed.

## 5. W4: the bridge (`tools/arena-bridge`, TypeScript)
Implement `schema/bridge-api.md` and pass `tests/bridge_contract.rs` against your bridge
(`ARENA_BRIDGE_CONTRACT_URL`). Then go beyond the contract (the readiness review found these gaps in the driver):
- **Seat keys:** derive deterministically (e.g. HKDF of a master secret from env, the arena, the match and the slot), so
  a restart can keep committing and revealing without storing keys. Seats hold no SOL; the bridge's fee payer pays.
  Argue the custody model in writing: who could sign for a seat, and what is disclosed.
- **Durable idempotency:**
  - a write-ahead job log on disk, keyed by the gateway's idempotency key, that lives as long as the match;
  - in-flight de-duplication;
  - `create` takes up to ~60 s (the VRF callback): answer within the gateway's timeout (503 / 202 + poll) so a retry
    can't create a second match.
- **Resume from chain** (template: `daemon.ts` `driveMatch`): rebuild from the Arena tail, the InputBuf rings,
  `gate_reached` / `part_pending`, the director phase, and the Match status, then continue: crank, advance, end_sim,
  finalize, or abort.
- **Batching and error mapping:**
  - commits 5 per tx with a separate fee payer, reveals up to 12, advance alone;
  - filter by `elig_mask` / `commit_mask` first;
  - split and resend when a batch fails, and map the failing instruction's index back to its job;
  - check `slot < 12` locally (`SlotOut`);
  - fill `expected` on `WrongBeat` from `Arena.beat`;
  - map 60xx as well as 61xx (`SessionInvalid`, `Unauthorized`, `SlotNotAlive`, `InvalidChampion`).
- **Sender:**
  - separate lanes for cranks and for decisions / resends;
  - pipeline beat b+1's decisions while beat b cranks (interface §5);
  - the crank ladder 6000 → 4500 → 2250 → 1000 with resend (as `tools/keeper/crank.ts`);
  - blockhash refresh driven by slot age, not a fixed timer;
  - unique signatures without abusing the CU limit;
  - 150 ms World polling, one request in flight, never the account subscription;
  - RPC timeouts and 429 handling.
- **Stuck verdict:** "stuck" only when a landed crank at budget 1000 shows the compute limit was exceeded. RPC outages
  or expired blockhashes are retried, never treated as a stall. On a real stuck tick: `abort_match` + `abort_arena`,
  then the `Aborted` event to the gateway (it doesn't exist yet: see §7).
- **Events to the gateway:**
  - `GatedStart` with the seed from `Match.vrf_seed`;
  - `BeatAdvanced` with `drop_cut` and `deadline_slot`;
  - `GateReached` built from the polled account (cranks are fire-and-forget);
  - `Settled` after the finalize is confirmed;
  - `Aborted`.
- **Throughput:** one match needs ~34 crank tx/s against ~108 tx/s per sender (interface §11). Run 2 senders for
  headroom and failover. Design the **arena pool** for parallel matches (one match per Arena account; leases;
  per-arena InputBufs; shared map blobs if the program allows).
- **Commits:** long-lived committed accounts (markets, drop queue) use `commit_econ a=1` (fee vault) and the keeper's
  `topup.ts`. `Match` commits about once per match. List every commit per match in the proof.

## 6. W3c: settlement (program + bridge)
- **Crown for an agent champion (P9):** a mint variant whose recipient is the **ArenaVault**, not a human wallet, in
  both `finalize_match_action`'s Magic Action and the `mint_rewards` retry path. Keep the human paths unchanged.
- **ArenaVault:** an **undelegated** Solana-side PDA `["vault", arena]`, written by the Magic Action, so it never hits
  the commit cap. Record `match → asset` (and the agent identity the gateway gives) in it. Design the record so the
  account doesn't grow without bound: a ring, or one PDA per Crown.
- **`claim_crown`:** ed25519 through the precompile + the instructions sysvar. Use a **domain-separated** message that
  names the program, cluster, arena, match and asset (doc 06 §7's message can be replayed). The claim key comes from
  where? No account holds one today: design it (set by the gateway at `create` from the agent's registration, stored
  in the vault record), with a bounded callsign length.
- **Receipt prerequisites:** `write_receipt` needs the arena's DropQueue and 5 Markets. **[CHECK]** what the local
  arena has (arena 5 was set up with `PARTS=1`), and set up econ for the Arena arena. Define what happens to bets and
  refunds when a gated match aborts.
- Measure the Magic Action's CU with the vault write (today `40k + 110k × items`). Keep the arena `.so` within
  `--max-len 1500000`: report the size after W3c. Deploy-time note for later: W3c must be in the first devnet deploy,
  because a later upgrade costs another buffer (~9.4 SOL).

## 7. Interface and contract changes (coordinate, don't edit the gateway)
Propose **bridge-api v1.2** to the W2 session (write the proposal into your proof doc and your reply):
- **seat-level batching:** concurrent seat jobs, or a batch commit / reveal job (review G6). Today the gateway awaits
  each seat in series (~24 round trips per beat) and the contract test expects a commit to have landed when its job
  returns;
- `Aborted` and `Settled` events;
- `BeatAdvanced.deadline_slot`;
- the 60xx error mapping;
- the `final_alive` mask → `[u8; 3]` rule and its error;
- `await_gate` matching exactly `beat + 1` (G3).
Program changes go into `program-gated.md` v1.2. The gateway's own fixes (G1–G7) are the W2 session's job: check them
when you run the end-to-end.

## 8. Dependency on core (C1: the unfinishable tick)
The core session is making rush-core's per-slice cost bounded, with identical results:
- a route-metrics cache;
- exact culls and pose caches in `hazard_at` / `ball_near`;
- an sBPF test that fails if any `step_slice(SLICE_WORK)` crank exceeds ~1.0M CU on the stall Worlds plus an
  adversarial fixture.
If that bound can't be met, version-gated metering follows, which needs my OK and moves every pin. Until C1 lands:
- run R5 with seeds known to finish;
- your stuck-verdict / abort path must handle a real stall cleanly;
- when C1 lands, re-run W2 pin seed 1 and random seed 7 on chain and the full gated suite, and update the pins if core
  had to change results.

## 9. Gates (what "Phase 2 done" means)
1. **Program:**
   - every P-fix has a test;
   - gated suite green at a clean commit;
   - upstream suites (econ 8/8, p6, harden) on both builds;
   - `cargo test -p fall_rush` with and without `arena`;
   - the strict identity check passes (live build unchanged);
   - interface v1.2 published.
2. **Bridge:** `bridge_contract.rs` green against `tools/arena-bridge`. A bridge **killed mid-match** (mid-beat, and
   between advance and gate) resumes and finishes the match with chain = preview. Ran 2 matches in parallel on 2
   arenas.
3. **W3c:**
   - an all-agent match settles: receipt written;
   - the Crown minted to the ArenaVault with its record;
   - `claim_crown` transfers it with a valid signature and rejects replayed, wrong-domain and wrong-key signatures;
   - an aborted match refunds as designed.
4. **R5, local end-to-end:**
   - gateway (`arena-w2`, rebased, with G1–G7 fixed) + bridge + Arena program on the local MagicBlock stack;
   - **3/3 full 12-agent matches** with scripted house seats;
   - **gateway display = chain at every beat** (no P0);
   - settle + Crown to the vault;
   - wall time per match and per beat recorded.
5. Proof `docs/proof/A4-bridge.md` (bridge, R5) and A3 updated (fixes, W3c). Every cited log and dump committed, at a
   clean commit. STATUS updated.

## 10. Decisions that are mine
- devnet and its SOL budget (after Phase 2);
- any rush-core change (core's);
- the seat-key custody model if it needs disclosure to users;
- what agents' owners must do to claim a Crown;
- bet and refund rules for aborted matches;
- any semantic change that breaks W2's tests (propose it with a migration);
- dropping a Phase 2 item.
For everything else: decide, log it in the proof doc (options, evidence, the red team's best objection, the answer)
and move on.

## 11. Reply format at each milestone
- what you did;
- test results (counts, CU, sizes);
- interface / contract changes;
- **"Requests to W2 / core / mobile"**;
- **"Decisions for Akash"** (numbered, recommendation first).

Start by reading (§3), then fix P1–P8 and E1–E8 (§4), then the bridge (§5) and W3c (§6) in parallel where you can,
then R5. Don't wait between steps unless a decision is mine.
