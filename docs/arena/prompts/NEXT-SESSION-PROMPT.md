# Fall Rush Arena: the remaining implementation (one autonomous session)

Paste into a new Claude Code session opened in `~/Downloads/fall-rush-arena`:

> Read `docs/arena/prompts/NEXT-SESSION-PROMPT.md` and do all of it, autonomously, to the end. Multi-agent work and
> workflows are opted in.

---

You are the lead engineer finishing **Fall Rush Arena**: 12 players, a 4-round knockout computed on a MagicBlock Ephemeral
Rollup (Anchor program `fall_rush`, `--features arena`, ID `7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`). It also has a
crowd (markets + Chaos Drops), house agents and a caster, the agent skill, a 2D/3D spectator inside Byte Arena, and an
Android app with Ghost Duels. Phases A, B, D, F and F3 are **met**, and the game is live on devnet at app.fallrush.fun.
This session does the implementation that is still open (R0 to R9 below). Everything only Akash can do is listed in §5:
do not do those things.

## 1. Read first (in this order)
1. `docs/arena/STATUS.md` (checkpoint 3: phase table, open findings, waiting on Akash).
2. `docs/arena/decisions/FIN-DECISIONS.md` on `arena` **and** on `fin/duel2` (FIN-08 is only there).
3. `docs/arena/19-REMAINING-PLAN.md`, `docs/arena/20-LAUNCH-PLAN.md`, `docs/arena/prompts/FINAL-AUTONOMOUS-PROMPT.md`
   §2 (hard rules) and §5 (team protocol). Both still apply unless this file says otherwise.
4. Each task's proof note named in §4.

## 2. Hard rules (unchanged, never break them)
- Never touch `~/Downloads/FallRush`, the live program `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4`, its keepers or
  servers (gs1–gs3), or the main fallrush.fun site. Arena hosting is only what `scripts/arena-vps-deploy.sh` already
  deploys (app.fallrush.fun, the Arena containers). Use it the way the earlier `hosting:` commits did, never another
  script.
- Secrets live only in `~/.config/fall-rush/**` (mode 0600) and are passed as paths. Never print, log, commit or
  paste them. Never run `anchor keys sync`.
- **No git push**, no new outside accounts, no new public endpoints, no mainnet. Devnet SOL: only the balances
  already in the wallets, logged per spend in STATUS. Never ask for or try an airdrop or faucet. If a step needs more
  SOL, mark it `[MANUAL SOL]` and move on.
- Heavy jobs (sBPF builds, program suites, Unity, emulator, local MagicBlock stack, a4-r5) go through
  `scripts/heavy-lock.sh`, one at a time. Never wrap `p2-suites.sh` or `a4-r5.sh` in heavy-lock (the nested lock
  deadlocks). Disk: check `df -h ~` before a heavy job and stop at < 15 GB free.
- Determinism: native = WASM = sBPF = ARM64. Chain = display at every gate. The AUTO identity and all vectors stay
  unchanged unless the task is about them. The live build must stay the same program as its baseline (identity
  scripts).
- Honest claims only (doc 16 as updated by doc 17; `node scripts/check-claims.mjs` must pass). A failed bar is
  reported as failed, never reworded.
- Every fix gets a test that fails first. Work on `fin/<task>` branches (worktrees under `~/Downloads/`), merge into
  `arena` only after its gate passes, and commit with a clear message.
- Don't kill another session's jobs. If something you didn't start holds the heavy lock, wait.

## 3. How to run
- **Never end your turn while unblocked work remains.** In Claude Code, sending a reply ends the turn. So at each
  checkpoint (each task merged, or every ~3 h) write it to `docs/arena/STATUS.md` (phase table, findings, waiting on
  Akash, SOL spent), commit it, and keep going. Stop and message Akash only when (a) every remaining task is blocked
  on §5, or (b) a gate fails and none of the fallbacks in this file applies.
- Team: you lead, with at most 3 builders in parallel (separate worktrees, separate files), one reviewer per merge,
  and one verifier who re-runs the gate from a clean tree. For a real design choice, run the debate from
  FINAL-AUTONOMOUS-PROMPT §5 (advocates, red team, judge, lead decides) and log it as the next `FIN-NN` in
  FIN-DECISIONS (FIN-08 is on `fin/duel2`, so the next is FIN-09). For a decision that is Akash's, pick the reversible
  default, log it, add it to "Waiting on Akash", and continue.
- Order: R0 first. Then R1, R2, R3 and R9 in parallel, then R4, then R5–R8. Everything needing the heavy lock queues.

## 4. Tasks

### R0: Triage the uncommitted work (first, ≈ 30 min)
- `arena` has uncommitted Unity edits: `Mobile/Net/PhoneInputPolicy.cs` (+17), `OnChain/Session/OnChainSession.cs`
  (+64), `Mobile/Tests/MobileInputTests.cs` (+91), `Settings/Mobile_RPAsset.asset`, and
  `ProjectSettings/{MultiplayerManager,ProjectSettings}.asset`. Plus untracked `docs/media/mobile-teaser/`. They
  probably come from an earlier session's phone-input-share work (R4). Check with `lsof` / `ps` that no Unity or session
  is writing them. Read the diff. Move it onto `fin/r4-input` (`git stash` → branch → `stash pop`) and leave `arena`
  clean. Never discard it. The ProjectSettings/RP asset changes may be Unity noise: keep only what the code needs, and
  note why.
- `docs/media/mobile-teaser/`: leave it untracked unless it is clearly a deliverable. Note it in STATUS.
- `~/Downloads/cp-d2-bridge` has old uncommitted bridge edits (`app.ts`, `bridge.ts`, `emulator/chain.ts`,
  `test/r5-findings.test.ts`). Compare them with what is now on `arena` (B1–B5 are merged). Port any test or behaviour
  not covered, or record "superseded by <commit>" in STATUS. Don't modify that worktree.

### R1: Ghost Duel under the size bar, then merge (`fin/duel2`)
State: the dedicated pool PDA and FIN-08 split (the forger gets half) are on `fin/duel2` (6 commits, latest a3fe034+),
with 14 LiteSVM tests, a real local MagicBlock base↔ER run PASS (28 checks) and all identity gates passing. The `.so` is
**1,450,936 B, 928 B over the 1,450,008 B bar**. Read `docs/proof/A10-duels.md`.
1. Cut ≥ 1 KB (aim for 2 KB of headroom) **without changing behaviour**. Measure each cut. Candidates:
   - shorter or deduplicated error and `msg!` strings;
   - shared account-validation helpers across the Duel instructions;
   - merging the Duel ix handlers that only differ in constants;
   - moving cold paths out of `#[inline(always)]`;
   - removing dead code under `--features arena`;
   - an `Option` / `Box` layout that shrinks the Anchor (de)serialisers.
   Never change opt-level, LTO or the toolchain: that breaks the "live build = baseline" identity.
2. Gate: `.so` ≤ 1,450,008 B; the 14 Duel tests and the program suites (`scripts/p2-suites.sh`, not in heavy-lock) green;
   `scripts/w3-identity.py` / `scripts/p2-identity.sh` / `scripts/a10-auto-identity.sh` pass; the local MagicBlock Duel
   run passes again. Then merge `fin/duel2` into `arena` and add the proof to A10 §(next).
3. Fallback if 928 B cannot be cut safely: don't merge the size-breaking part. Log FIN-09 (options: Akash raises the bar
   to ≈ 1,451,000 B, or the Duel ships as a later upgrade) and continue.
4. Devnet upgrade: needs ≈ 10 SOL temporarily in a buffer on the deployer, which holds ≈ 0.008 SOL. Mark it
   `[MANUAL SOL]`. Prepare the exact command and a dry run in A10 and don't execute it.
5. Mobile M4 (Duel screen): `Mobile/Duel/*` and `GhostDuelTests` exist. Wire them to the merged program for the
   **local** stack and the emulator. The devnet run waits on the upgrade.

### R2: Merge `fin/d-frames-3d` (1 commit: Arena Core reads frames v1.1)
- Rebase on `arena`. Run the Arena C# tests, `ArenaFinalFramingTests` (295/295 + 186/186 over the recorded devnet
  stream), the WebGL build and its identity (`m0-android-webgl-identity.sh` / the W6 identity rule, FIN-02 default),
  and a recorded plus a live devnet watch in 3D (T1 ≥ 30 fps, T3, T5).
- Merge. Redeploy the spectator site with `scripts/arena-vps-deploy.sh --site` only if the gate passes, and record the
  loader hash, as in 33acb76.

### R3: Gateway `/v1/act` beat guard (`services/arena-gateway/src/byte.rs`, ≈ line 415)
- Add an **optional, additive** `beat` field to `POST /v1/act`. When it is present and ≠ the current beat, refuse
  with a clear typed error: 409 plus `{error:"stale_beat", beat:<current>}`. When it is absent, behave as today, so
  Byte's uploaded spec keeps working.
- Expose the current beat in `/v1/state` if it isn't there. Update `skills/fall-rush-agent/reference/api.md`, the
  templates (send `beat`), the house agents (send `beat`), and the gateway schema.
- Don't change the entries already uploaded to Byte. Note in `docs/arena/byte/SUBMITTED.md` that the field is optional
  and backward-compatible.
- Tests: the gateway suite (98+), the house-agents vitest, the skill harness test. Redeploy the gateway with
  `arena-vps-deploy.sh --only gateway` after the gate passes.

### R4: Phone input share 78–81 % → ≥ 95 % (emulator), branch `fin/r4-input` (starts from the R0 stash)
- Measure first with the N1 A/B harness (A11 G4 / N1 rows, `local-arena.sh` lead13). Find where the 19–22 % goes:
  - acts arriving after the commit deadline;
  - relay round-trip;
  - the session-key sign time;
  - beats the phone never saw.
  Fix the cause, for example sending earlier against the gate deadline, pipelining sign and send, or a relay fast path.
  Don't relax the 95 % bar and don't count AUTO acts as human ones.
- Gate: the emulator share ≥ 95 % over ≥ 3 full matches; EditMode green (249+); release APK rebuilt with the same
  keystore; identity unchanged. If 95 % is not reachable on the emulator, report the measured number and the remaining
  cause honestly in A11 (the real phone may differ, M-8).

### R5: Agent quality (C1): one bounded attempt
- The quality bar fails: the LLM agents have no edge over AUTO (A5). Read the budget cap in
  `~/.config/fall-rush/arena-w5/` (don't print it). If there is no cap or no budget left, mark `[MANUAL M-4]` and skip.
- Otherwise run one debate on the cause, for example the prompt lacking the frame features AUTO uses, slow decisions
  arriving late, or no lookahead. Make one improvement and run the same quality run (`finish-step5.sh`) within the cap.
  Report pass or fail as measured. Never reword a fail.

### R6: Byte, everything that doesn't need Akash
- Read `docs/arena/byte/SUBMITTED.md`. If the session's existing Byte access still works, re-run the private run
  (the last one ended when Byte's server restarted) and do T3 (broadcast) and T4 (10 min unattended). Stay within the
  400 calls / 12 s / 64 KB limits. If publishing or access needs Akash, mark it `[MANUAL M-12]`, and have T3 / T4
  scripts ready to run in one command.

### R7: QA that costs no SOL
- On the local MagicBlock stack: a load test (N parallel 12-agent matches plus spectators) and chaos tests (kill the
  keeper / gateway / bridge / RPC mid-beat and mid-Final, then resume). Put results in a new `docs/proof/A13-qa.md`.
- Devnet load + chaos only within the SOL in the wallets after keeping ≥ 0.05 SOL on the game authority for demos.
  Otherwise mark `[MANUAL SOL]` and leave doc 16 saying "not run on devnet".

### R8: Submission prep (no push, no submit)
- Re-run `check-claims.mjs`. Update README, PROOF, doc 16 §6 and the track checklists in `docs/arena/submission/` with
  R1–R7's real results. Produce screen captures and finished scripts and captions for the three videos (Byte ≤ 90 s,
  Mobile, Best Overall) per `A11-demo-shotlist.md`. Write `docs/arena/submission/AKASH-FINAL-STEPS.md`: the exact
  push / tag / submit commands and links, in order.

### R9: Housekeeping
- Retire worktrees whose branches are merged, and only those with no running jobs (`git worktree remove`; branches
  stay).
- Rewrite STATUS as one current file at the end.

## 5. Akash's (never do these; list them in STATUS → "Waiting on Akash")
- Devnet SOL: ≈ 2 SOL to the game authority `4d3oNJDNuQRojMcL8EtRJ3nJxx9vkULn6PTi91pkfQSS` (≈ 0.145 left, ≈ 10 matches),
  and ≈ 10 SOL to the deployer `31NgH49nPC6JV6Gu3CWRzwZBptQM6eUA2SfMxiWAGY4o` for the Duel upgrade.
- FIN-08 / FIN-09 size bar (if R1 can't trim), FIN-01 house claim key, FIN-02 W6 identity rule.
- The real phone test (M-8) from app.fallrush.fun/download, wallet approvals (M-9), and copying the RUSH mint key for M3.
- The LLM budget (M-4), Byte publication and account steps (M-12).
- Backups of `~/.config/fall-rush/android/` and `~/.config/fall-rush/arena-devnet/`; Cloudflare SSL Full (strict);
  rotating the Helius key.
- Filming the videos (M-13), `git push`, the repo going public, the tag, submitting to Dev3pack (M-14).

## 6. Done means
R0–R9 each merged with its gate passed, or recorded as blocked on a §5 item or as an honest fail. `arena` is clean,
STATUS is current, check-claims passes and `AKASH-FINAL-STEPS.md` exists. Then send one final message: what was merged
(with commits), what passed or failed with numbers, SOL spent, and Akash's remaining steps in order.
