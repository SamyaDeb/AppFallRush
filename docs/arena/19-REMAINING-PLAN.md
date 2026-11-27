# 19: Remaining work, phase by phase (from the merged base, 2026-11-28)

**Status:** authoritative for what is left. Doc 18 still holds the ground rules (§0), ownership (§4) and the sync
checklist (§6); this doc replaces doc 18 §1b, §2 and §3 for everything not yet done. Work the phases in order; a phase
is done only when its **Gate** is met and its proof note is committed.

## 0. Where the code is now

All work branches are merged into `arena` (backup of the pre-merge tip: `backup/arena-pre-merge-20261128`):

| Merged | What it brings |
|---|---|
| `cp/r5` (includes `arena-cp`, `cp/a-core`, `cp/c-gateway`, `cp/c2-gateway`, `cp/d-bridge`, `cp/f-markets`) | C1 bounded CU (max 525,752 per slice), gateway G1–G7 + bridge-api v1.2, W4 bridge, markets + Chaos Drops in the bridge, R5 harness (`scripts/a4-r5.sh`, `tools/arena-bridge/r5`) + 6 dry runs |
| `cp/d2-bridge` | bridge + emulator on the final program `f746af6`, d2 review fixes (A4 §10, was §9 on the branch) |
| `cp/e-settle` | program v1.2, P1–P8, W3c settle (receipt, `finalize_match_action`, Crown → ArenaVault, `claim_crown`), CP-07, review fixes; `.so` 1,405,088 B |
| `w5/gateway-requests`, `arena-w5` | gateway R-2…R-5 (SSE resume, house-caster route, phase events); house agents + caster (`services/house-agents`), real-chain runs (A5) |
| `arena-w6` | spectator: `tools/arena-frames`, 2D page `web/app/src/pages/arena/`, Unity `Scripts/Arena`, 3D WebGL spectate (A6-spectator) |
| `arena-mobile` | M0, M2 Watch, M3 Bet + Chaos, M4 stub stage, M5 size cuts (A11), tests queued for a Unity run |

`arena-w2` / `arena-w3` / `arena-p2` are fully contained (rebased copies). **Not merged:** uncommitted bridge work in
`~/Downloads/cp-d2-bridge` (`app.ts`, `bridge.ts`, `emulator/chain.ts`, `test/r5-findings.test.ts`, ≈ B1–B5): commit
it there and merge, or redo it in Phase A step 3.

**Light checks on the merged tree (28 Nov, before Phase A):** `cargo test -p rush-core --release` 90 + 4 passed (2
ignored); `services/arena-gateway` `cargo test` 65/65; `tools/arena-bridge` `npm test` 72/72; `services/house-agents`
vitest 54/54. Not yet run (heavy, lock was busy): sBPF build + program suites, identity, LiteSVM, Unity, web/app.

Done: Phase 0, Phase 1 (gates passed). Built but not gated: Phase 2, 3, 4, markets. Not started: W8 skill, ghost
bodies + Duel program, devnet, Byte live, QA + submission.

## 1. How to work a phase

1. One Claude Code session per phase (or per track inside a phase), in its own worktree from `arena`:
   `git worktree add ../fra-<phase> -b <phase> arena`. Paste the phase section below as the prompt, plus the docs it
   names.
2. Heavy jobs only through `scripts/heavy-lock.sh <label> -- <cmd>` (sBPF builds, LiteSVM, local stack, Unity, long
   matches). Do **not** wrap `p2-suites.sh` / `a4-r5.sh` in heavy-lock (they lock inside; nesting deadlocks).
3. Every fix gets a test that fails before it. Every phase ends with an independent review of its diff, findings
   fixed, the gate re-run, and the proof note committed.
4. Merge the phase branch into `arena` (`--no-ff`), update `docs/arena/STATUS.md`, then start the next phase.
5. Anything marked **[AKASH]** waits for Akash; ask early (list in §11), work around it, never guess.

---

## Phase A — Stabilise the merged base (≈ 2–3 h) · now

**Goal:** the merged `arena` is green as one tree before anyone builds on it.

1. Run the suites on the merged tree (heavy ones under the lock):
   - `cargo test -p rush-core --release` + `vectors check` (10/10) + `scripts/p1-check.sh`
   - `scripts/p2-suites.sh` (program gated / econ / p6 / harden on both builds; identity `scripts/w3-identity.py`)
   - `cargo build-sbf --features arena` → size ≤ 1,500,000 B; live build = same program as the baseline
   - `services/arena-gateway`: `cargo test` (full, incl. `w5_requests.rs`, `bridge_contract.rs`)
   - `tools/arena-bridge`: `npm test` (66+) and `npm run typecheck`
   - `services/house-agents`: `npx vitest run`, `npm run typecheck`
   - `web/app` arena page tests; W6 C# core tests; mobile reflection runner (23/23)
2. Fix anything the merge broke (most likely: gateway code from `w5/gateway-requests` against G1–G7, bridge tests
   against the final program). Each fix with a test.
3. Bring in the `cp-d2-bridge` uncommitted work (see §0) or drop it explicitly.
4. Rewrite `docs/arena/STATUS.md` as one current file (the merge kept every branch's section side by side).
5. Retire the merged worktrees once nobody runs jobs from them (`git worktree remove …`; branches stay).

**Gate:** every suite above green at one commit on `arena`; STATUS current. Proof: a short `docs/proof/A7-merge.md`.

## Phase B — Real R5: local end-to-end gate (≈ 6–8 h) · after A

**Goal:** the Phase 2 gate from doc 18, without shims. Read: A4 §9.4–9.6, `interfaces/bridge-api.md`,
`interfaces/program-gated.md`, `interfaces/markets.md`.

1. Bridge fixes (tools/arena-bridge), each with a failing-first test:
   - **B1** lifecycle instructions with a writable authority (`request_deal`, `finalize_match`, …) go on an
     authority-paid lane;
   - **B2** `ARENA_W3C=1` from the environment (`startFromEnv`);
   - **B3** `start_sim` / `start_final` append DropQueue + market_0…4 when `w3c`;
   - **B4** Crown: `finalize_match_action`, or `mint_rewards(13)` retried after the Match is back on Solana;
   - **B5** finalize after a failed undelegation: no resend on 3007, wait with backoff, `ALERT_undelegation_stuck`.
2. **G1** (gateway): house seats get a claim key + callsign so an agent champion owes a Crown (CP-02 model A).
3. Harness: `--kill mid-beat` waits for a partial commit mask; `--kill` works with `--rounds full`; remove the need
   for `--bridge-shim w3c`.
4. **S1**: clone the committor program `ComtrB2K…` in `scripts/w3-local.sh` too.
5. Check the `drops_case` "overwrites values in the frame" sBPF warning (core + program).
6. Gate runs (release gateway, clean tree, no `--dry-run`, no shim): `--matches 3 --rounds full`, `--kill mid-beat`,
   `--kill advance-gate`, `--parallel 2 --rounds full`. Commit every result dir under `docs/proof/a4/r5/`.

**Gate:** 3/3 full 12-agent matches, display = chain at every gate, P0 = 0, each settles with the Crown owned by the
ArenaVault PDA, 5 markets settle, ≥ 1 Chaos Drop landed, both kills resume, 2 parallel matches complete. Proof A4 §11.

## Phase C — Agents, caster, agent skill: Phase 3 gate (≈ 8–10 h) · C1 now, C2 after A

**C1 — W5 finish** (`services/house-agents`; blocked on **[AKASH] LLM budget / usage limit**):
1. `bash services/house-agents/finish-step5.sh` (≈ $3–4): 20/40-match quality run, LLM vs AUTO settled.
2. Narrated caster over a full match on the R5 stack; live 20-trial injection test; LLM load test.
3. Decide W5-07 (quality bar) and Claude-only vs a second provider **[AKASH]**.

**C2 — W8 agent skill** (`skills/fall-rush-agent/`, doc 11; not started):
1. `SKILL.md`, `reference/api.md` generated from the frozen gateway API (`services/arena-gateway/schema/`),
   `rules.md`, `playbook.md`.
2. `harness/local-sim.mjs` on `rush_core.wasm` (same intent semantics as the program), `run-agent.mjs` with stats.
3. Templates `cautious` / `reckless` / `bully`; a test that each template plays a full local match.
4. A fresh Claude Code session, given only the skill, builds an agent and enters a local gateway match (doc 11 §1).

**Gate:** one full match where every seat is an agent via the public API (house + one outside agent built from the
skill), narrated by the caster, within the Byte call budget; the skill harness plays a match. Proof A5 §13.

## Phase D — Spectator finish (≈ 4–6 h) · parallel with B/C

Read: `docs/proof/A6-spectator.md` §4, `docs/arena/decisions/W6-DECISIONS.md`.
1. Gateway frames.md v1.1 (additive): `world_bytes` on round_start / beat, real round_start tick, market / chaos /
   crown / radio messages, event kinds bump / near_miss / lid_open (W6 requests; W5 R-6, R-7 odds).
2. Spectator uses them: odds bar, Chaos banner, Crown moment; `?chain=local` label for local-validator runs.
3. Watch a live R5 (real local chain) match in 2D and 3D.
4. Hosting plan for the spectator site on **our** subdomain (never fallrush.fun), `assemble-site.mjs`, CSP header
   check (A6-spectator §5) — deploy only with **[AKASH]** OK.
5. Hand the Arena C# to mobile (M2 needs W6's Arena scripts in the app).

**Gate:** 2D and 3D play a recorded and a live local-chain match; T1 / T3 / T5 pass for 3D. Proof A6-spectator §7.

## Phase E — Core: ghosts, Duel program, sync 2, tuning (≈ 8–12 h) · after A

1. **Ghost bodies** (`crates/rush-core`): kinematic body replays a recorded track, pushes players, cannot be pushed;
   active only when a Duel loads ghosts. AUTO identity (24 matches) + all vectors unchanged; new ghost vectors
   native = WASM = sBPF = ARM64.
2. **Duel program** (no owner yet: assign one): `open_duel` / `submit_run` / settle with optimistic verification
   (doc 10 §3), step budget, LiteSVM tests.
3. **Fall Rush sync 2** before devnet (doc 18 §6 checklist).
4. Tuning (not blocking): ROB steal cooldown, weak `block` / `knock_down` / `hunt` / `bait` / `patient`.

**Gate:** ghost vectors on all four targets; a Duel run replayed byte-exact and settled in LiteSVM. Proof A1 §10 +
`A10-duels.md`.

## Phase F — Devnet (≈ 6–8 h) · after B (+ E3), needs **[AKASH] OK + wallets**

Read: `docs/proof/A6-devnet-plan.md` (draft, measured slot 10.02 ms, ≈ 19.9 SOL peak, ≈ 10.4 locked).
1. Finalise A6 plan with the final merged `.so` size; send to Akash; get OK + wallet paths.
2. Deploy the Arena program (`--max-len 1500000`, W3c + markets in the first deploy), config, 2 pool arenas, maps,
   delegation, fee-vault top-up.
3. Gateway + bridge on our server / subdomain (secrets in env, seat master per CP-03).
4. 5 gated 12-agent matches with markets and drops; replay byte-exact; PROOF table.

**Gate:** 5/5 settle on devnet, display = chain every beat, markets settle, Crown in vault. Proof A6.

## Phase G — Mobile finish (≈ 10–14 h) · parallel; most steps need the phone

Read: `docs/arena/prompts/MOBILE-REMAINING-PROMPT.md`, `docs/arena/reviews/MOBILE-REVIEW.md`, A11.
1. Run the queued Unity pipeline under the lock: EditMode → dev APK → device check → M2 watch runs → M3 crowd match
   (local stack) → N1 A/B.
2. **[AKASH]** phone over USB: M0/M1 on the real phone (touch, ≥ 50 fps, full on-chain match, session key on phone).
3. Relay over `wss://` on our server **[AKASH]**; MWA identity domain (S8) **[AKASH]**.
4. M2 Watch against devnet (after F); M3 a devnet bet settles + a drop lands from the phone.
5. M4 Ghost Duels (after E1 + E2): portrait Duel, replay = chain, settles.
6. M5: signed release APK, push, share link, video filmed on the phone; dApp Store only if Dev3pack requires it.

**Gate:** Solana Mobile checklist (doc 16): an app on a real phone that plays, watches and bets.

## Phase H — Byte live + League runs (≈ 4–6 h) · after F, C, D; needs **[AKASH]**

1. Byte registration / publication; answers to [ASK BYTE] (WebGL capture, caster role, call limit).
2. A private Byte run; caster live; watchUrl capture tests T2–T4 inside Byte.
3. Outside agents via the skill; League matches with spectators; metrics captured.

**Gate:** doc 13 §2 quality bars; a Byte run completes within the call budget.

## Phase I — QA, tuning, submission (≈ 6–8 h) · last

1. Load (N matches × 12 agents + spectators) and chaos tests (keeper / gateway / RPC kills) on devnet.
2. Doc 16 rewritten with doc 17's claim; README (link the `hackathon-start…main` diff), PROOF.
3. Videos: Byte, Mobile (phone-filmed), Best Overall.
4. Submission checklists; [ASK DEV3PACK] answers reflected honestly (pre-kickoff code provenance).

**Gate:** submitted.

---

## 10. Order and parallelism

```
A ──► B ──► F ──► H ──► I
│     └──► (B unblocks C's narrated match on chain, D's live view)
├──► C1 (needs LLM budget)      C2 skill (after A)
├──► D (parallel)
├──► E ──► F (sync 2) ; E ──► G5 (Duels)
└──► G (parallel; phone-gated steps wait)
```
Critical path: **A → B → F → H → I**. Start C2, D, E and G1 as soon as A is green.

## 11. Waiting on Akash (ask now)

| Item | Blocks |
|---|---|
| CP-02 claim-key model (A now, D later recommended) + CP-03 custodial-seat disclosure wording | B2, F |
| Drop refunds for unlanded late drops (CP-07, recommended none, disclosed) | F markets |
| Anthropic Console usage limit / LLM budget; second provider; W5-07 quality bar | C1 |
| Devnet OK, deployer + game-authority wallet paths (≈ 20 SOL peak) | F |
| Server + subdomain for gateway, bridge, spectator, mobile relay (`wss://`) | D4, F3, G3 |
| Test phone (USB debugging), MWA identity domain, dApp Store decision | G |
| Byte registration; [ASK BYTE] questions | H |
| [ASK DEV3PACK]: pre-kickoff Arena code, Solana Mobile rules | I |
| Owner for the Duel program | E2, G5 |
