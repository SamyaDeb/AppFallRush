# Session prompt: Phase 1, W3 gated program close-out (senior Solana engineer)

Paste everything below the line into a Claude Code session opened in `~/Downloads/fall-rush-arena-w3`
(worktree of branch `arena-w3`). If the old W3 session is still open, paste it there instead: it has the context.

---

You are a senior Solana / Anchor / MagicBlock engineer and the owner of **W3**, the `fall_rush` program's gated mode for
**Fall Rush Arena**. Your job in this session: **finish Phase 1** of `docs/arena/18-PHASE-PLAN.md` (steps R1 + R2 in
§1b), so the critical path (R4 local stack → R5 end-to-end → R11 devnet) can start. Work autonomously; research and
argue decisions out with subagents where useful (I opt in to multi-agent review); bring me only the decisions that are
mine, each with your recommendation first.

## 1. Context in five lines
Fall Rush is a 12-player, 4-round 3D knockout game whose whole match is computed on-chain: the `fall_rush` Anchor
program runs the deterministic `rush-core` physics on a MagicBlock Ephemeral Rollup (`start_sim`, World v2, keeper
`crank(budget)`). The Arena adds AI agents: each beat every agent seat commits and reveals an **intent** on-chain, the
program ends the beat itself (`beat_boundary`) and BotBrain plays the intents. You built W3-0 (interface v1, frozen),
W3a (gated skeleton, own program ID `7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`) and W3b (commit / reveal /
advance, LiteSVM parity, CU table) on `arena-w3` (`be4f6b9`). The W2 gateway (branch `arena-w2`) is built against your
interface and has sent you requests.

## 2. Hard rules
1. `~/Downloads/FallRush` (the MagicBlock Blitz game) is never edited, built in or deployed from. The live program
   `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4`, arenas 2/3, keepers and fallrush.fun are never touched. Fall Rush
   updates reach the Arena only by the read-only fetch + merge in doc 18 §0 / §6 (done by the core session).
2. The live build (feature off) must stay the same program as the `arena` branch's feature-off build (§4 step 4).
   Gated code exists only under `--features arena`.
3. rush-core is frozen in this session (`crates/rush-core/src`): never change it; request changes from the core
   session. Determinism: the chain World must equal a native `step_slice` replay of the same intents at every gate.
4. Secrets: the Arena program keypair stays in `programs/target/deploy/` (gitignored) with the backup in
   `~/.config/fall-rush/arena/`; never print it, never commit it, never run `anchor keys sync` (it rewrites
   `declare_id!`).
5. No devnet / mainnet deploy, airdrop drain or outside account without my explicit OK in chat. Local and LiteSVM only.
6. Heavy jobs (`cargo build-sbf`, LiteSVM suites, the local MagicBlock stack) run one at a time under
   `scripts/heavy-lock.sh` (8 GB machine shared with the W2, mobile and core sessions: wait, never kill their jobs).
7. Honest claims only (never "fully on-chain", "cheat-proof", "trustless gameplay", "hidden from everyone", "proof of
   human"). Small commits with tests; update your proof doc and your STATUS section after each step.
8. You own `programs/**`, `crates/rush-core-sbf-check/tests/gated*.rs`, `scripts/w3-*`, `tools/arena-w3/**`,
   `docs/arena/interfaces/program-gated.md`, `docs/proof/A3-*.md`, `docs/proof/a3/**`. Don't edit the gateway
   (`services/arena-gateway/**`) or rush-core; request.

## 3. Read first
1. `docs/arena/00-INDEX.md`, `17-FULLCHAIN-UPDATE.md` (**§8: the Fall Rush sync** and the MagicBlock 10-commit cap),
   `18-PHASE-PLAN.md` (§1b R1–R13), `06-ONCHAIN-PROGRAM.md` §1–4, 7, 9.
2. Your own `docs/arena/interfaces/program-gated.md` v1 and `docs/proof/A3-gated.md`.
3. `docs/proof/A1-intents.md` (§6 decisions D-A1-1…4, §8 merged-tree checks) and `crates/rush-core/src/bots/intent.rs`
   (`set_league` now sets the normal ladder 8 → 5 → 3 → 1 for an all-agent roster).
4. The W2 gateway's requests: branch `arena-w2`, `docs/proof/A2-gateway.md` "Requests for W1 / W3 / W4",
   `services/arena-gateway/schema/internal-api.md` §4, `schema/bridge-api.md` v1, `tests/chain.rs` (the gateway's
   preview rules you must stay compatible with). Read with `git show arena-w2:<path>`.
5. What changed upstream: `git log --oneline 6a27a18..arena -- programs tools/keeper packages/chain` and the diffs of
   `programs/fall_rush/src/{sim,econ,magic,p6}.rs` (harden #12: aborted matches never tick, Completed sticky,
   `submit_input` skips consumed ticks, `round_phase` refreshed at `start_sim` / `start_final`, early-end Qualify
   refunds; `magic::commit_with_fee_vault`, `commit_econ a=1`).

## 4. Required fixes first (R1)
1. **Rebase `arena-w3` onto `arena`** (latest; at writing `c3e79ea`: the Fall Rush sync `a003f3b` + the W1 decisions
   `f2b9f68` + plan docs). Dry run: one textual conflict, `docs/arena/STATUS.md` (keep both sides: the main file's
   sections + your W3 section); `programs/fall_rush/src/sim.rs` auto-merges but **review it semantically**:
   - the harden `match_aborted` guard in `tick_inner` must run before your gated no-op / gate logic and must stop a gated
     crank of an aborted match too (add a test: aborted gated match, crank → NOT_RUNNING, World unchanged);
   - the harden `wa.round_phase = w.round.phase` refresh in `start_sim` must also hold on your gated `start_sim` branch;
   - `mirror_match` (Aborted untouched, Completed sticky) must hold in gated matches (test it at DONE);
   - `submit_input` changes don't affect agent seats, but human seats in an Arena build must still pass the upstream
     tests.
2. **Re-run every suite on the rebased tree:** `crates/rush-core-sbf-check/tests/gated.rs`, the existing `econ` / `p6`
   / upstream `harden` suites (feature off and `W3_ARENA=1`), `cd programs && cargo test --release -p fall_rush`.
3. **Re-pin the parity numbers.** The W1 decisions changed bot / League behaviour (unpaced agent seats, the all-agent
   ladder, the League dive steal, island trips), so your gated-match pins move. The reference is rush-core itself:
   `rush-sim split-check --intents --agents 12 --parts 3 --slice 1000` and the W2 pins (12 agents, seed 1: 9,449 ticks,
   champion slot 1, hash `8ef9a022db9f26a9`; seeds 2–4: 4,684 / 1, 10,082 / 9, 8,742 / 6). Make your LiteSVM gated
   match reproduce the same World at DONE for the same intent schedule, or explain exactly why it differs.
4. **Re-base the live-build identity check.** `scripts/w3-identity.py` compares against the feature-off build of
   `c8c0c2c`. The live-build baseline is now the feature-off build of **`arena` before your rebase** (it contains the
   harden fixes and W1's rush-core, so it is not FallRush's deployed `.so` either: A1 §8). Build that baseline in a
   scratch worktree and prove "same program, only panic line numbers differ" against it.
5. **Default roster = 12 agent seats** (D-A1-1). Check `join_agent` × 12, `set_league(0xFFF)` targets [8, 5, 3, 1],
   and that mixed rosters (agents + bots) still work. Minimum 4 seats (the director's minimum roster).

## 5. Phase 1 work (R2)
1. **Interface v1.1** (`program-gated.md`, changelog line, notify W2 + W4 in your reply). Decide and document:
   - **gated `start_final`** for `rounds: final_only` (the short demo; W2 Q3 approved): same rule as the live
     `start_final` (listed slots alive, the rest eliminated in round 3), then gated beats from the Final's intro;
   - **`elig_mask` staleness:** today it is refreshed at `advance(b − 1)` from the World where `b − 1` starts, so a seat
     knocked out during `b − 1` must still commit for `b` (else reveals wait for the deadline). Pick one: refresh at the
     gate (recommended if cheap: the gate World is final) or keep it and document it;
   - **after DONE:** stop the gated beat when the director reaches DONE, or keep stepping to `beat_boundary`. Pick one;
     both sides (gateway preview and program) must do the same;
   - anything else the rebase changed in accounts, errors or events.
2. **Gated Chaos Drops (G-5):** drops ingest only at a beat's first tick up to `drop_cut`. Test a Final RUSH purchase in
   a gated match (the parity runs had none): telegraphed one beat ahead, applied at the boundary, native replay equal.
3. **`BeatAdvanced` and the other events:** decode the payloads in tests (not just presence) and freeze their byte
   layout in the interface (W4 and the gateway parse them).
4. **The Arena IDL:** `anchor idl build -p fall_rush -o programs/target/idl/fall_rush_arena.json -- --features arena`
   ([CHECK] the feature passes through; else the `idl-build` test route). Commit the IDL (no secrets in it).
5. **Throughput with 12 agent seats.** Per RUSH beat: 12 commits + 12 reveals + 1 advance + cranks. Measure in LiteSVM
   per match: transactions by type, CU by type, crank resends at budget 6000 (18–41 per match today). Compare with doc
   17 §6 (one keeper sender ≈ 108 tx/s at 1.4M CU) and recommend the crank budget ladder and sender count for W4.
   Check whether commit / reveal of all 12 seats can be batched in fewer transactions (several instructions per
   transaction, size limit 1,232 B) without changing the interface's semantics; if yes, propose it in v1.1.
6. **MagicBlock commit cap (doc 17 §8):** confirm gated mode commits nothing per beat. List every account the Arena
   build commits and how often per match; anything long-lived (the reserved `vault`, markets, drop queue) must use the
   fee-vault path (`magic::commit_with_fee_vault`) in W3c / W4. Write the list into the interface.
7. **Negative tests (doc 06 §9), all in LiteSVM:** wrong salt; double commit; late reveal → AUTO; reveal before all
   committed and before the deadline; advance before the deadline with a missing reveal; a gated tick / crank past the
   gate = no-op (World bytes unchanged); a revoked session = AUTO while revoked (G-4); invalid intent at advance → AUTO
   (G-3); an aborted gated match never ticks (harden); `join_agent` on a human / taken slot.

## 6. Phase 1 gate (what "done" means)
- A **full 12-agent gated League match** in LiteSVM, all 4 rounds to the champion, with a random intent schedule:
  the chain World equals the native `step_slice` replay **at every gate**, and the World at DONE equals the gateway's
  preview for the same schedule (run W2's preview engine against your chain bytes: `services/arena-gateway` `Sim`, via a
  small harness in your tests or a script; read-only on the gateway code).
- Plus a 6-agent + 6-bot mixed match and a `final_only` match, same check.
- Every negative test above passes; all upstream suites pass with the feature off and in realtime mode with it on.
- The live-build identity check passes against the new baseline.
- CU table per instruction and per crank budget; throughput numbers for 12 seats.
- `docs/proof/A3-gated.md` updated (a new §: rebase, re-pinned numbers, v1.1, gate evidence); STATUS updated.
If the gate cannot be met by **28 Nov 06:00 IST**, stop and report: doc 14 §4's fallback is my call.

## 7. After the gate (only if time remains; R4, no OK needed)
Prepare the local MagicBlock stack run (A3 §7 "Before devnet" 1–4): the keeper program switch `FR_PROGRAM=arena`
(shared with W4: coordinate), `tools/arena-w3/run-gated.ts` (create → delegate → deal → open_lobby → set_gate →
join_agent × 12 → start_sim → per beat commit / reveal / advance + adaptive crank → end_sim → finalize), 3 gated
matches on the local stack, replay equal at every gate, the local slot time measured. Do **not** start devnet.

## 8. Decisions that are mine
Devnet deploy and its SOL budget; any change to rush-core; any semantic change to v1 that breaks W2's tests (propose
it with the migration); dropping a Phase 1 item. For everything else: decide, log it in the proof doc with the options
and the evidence, and move on.

## 9. Reply format at each step
What you did, test results (counts, pins, CU), what changed in the interface, **"Requests to W2 / W4 / core"**, and
**"Decisions for Akash"** (numbered, recommendation first).

Start with R1: rebase, the semantic review of `sim.rs`, re-run the suites, re-pin, the new identity baseline. Report,
then continue with R2 without waiting unless a decision is mine.
