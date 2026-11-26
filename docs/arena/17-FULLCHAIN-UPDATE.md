# 17: Fullchain update (OC-60): what changes for the Arena

**Status:** authoritative. Where this doc disagrees with docs 01–16, this one wins.
**Source:** Fall Rush `main` at `6a27a18` ("merge: fullchain, all 4 rounds computed on-chain (OC-60)").
**Evidence:** `docs/proof/fullchain/{FULLCHAIN-RUN,CONTRACT,RESEARCH}.md` and `PROOF.md` (judge match `Hxf8ae7y…`, replay 21,540/21,540).

## 1. What Fall Rush is now
- **All 4 rounds run in a MagicBlock Ephemeral Rollup.**
  - `start_sim`: the on-chain director runs lobby → Capsule Run → Goo Tower → Star Fountain → Lid Flip.
  - 12 players at 30 Hz, with `rush-core` as sBPF.
  - Ticks are driven by 2 rotating timed tasks plus a permissionless keeper `crank(budget)` (1.4M-CU transactions, slice 1000–6000 work units; the slice size never changes the result).
  - 11 devnet gate matches ran every round at 0.99–1.00× real time.
- **World v2** (`WORLD_VERSION_CHAIN = 2`): a full match through the director. `step_slice` skips slots that are out or done. v1 worlds step as before.
- **Receipt trust** `ALL_PROGRAM (4)`. Qualify markets are labelled ◆ PROGRAM.
- **Kill switches** `FC_ONCHAIN_ALL_A2/_A3` bring back the hybrid flow (OC-11). There is a per-match Classic fallback if the rollup isn't live within 60 s.
- **Replay** is chain-exact across map loads: `rc_step_chain`, `rc_chain_map/load` in `rush-core-wasm`, and `tools/p7/replay-check.mjs`.

## 2. Consequences for the Arena (decisions)

| Was (docs 01–16) | Now |
|---|---|
| Rounds 1–3 run in the gateway, recorded on-chain (BeatLog commitments); only the Final is gated on-chain | **Every round is computed on-chain in gated mode.** The program runs all 4 rounds through the director (`start_sim`). The gateway only collects intents and shows an optimistic preview. |
| `AR-02` intents inside `BotState` (+6 bytes per slot, World layout change, VERSION 3) | **AR-02 revised:** intents are **inputs beside the World** (`World::intents`, *not* encoded in canonical bytes). The World layout, `hash()`, the 2 KB budget and **every golden vector stay unchanged** (proven, §4). `VERSION = 3` signals "intent-aware bots". |
| League rule: new qualification counting in RoundState | Mark agent seats with a spare **slot-rules flag** `sf::AGENT = 1 << 5` (canonical but no layout change; 0 in every existing world). The rules count qualifying places among AGENT slots when any slot has the flag. **[CHECK]** `rules/{race,timed}.rs` qualify counts. |
| Final-only gating: `final_mode`, `gate_tick` on `Arena` | **Gate the whole match:** `Arena.gate_mode`, `gate_tick`, `beat`, `beat_deadline_slot`. In gated mode, `tick` and `crank` are no-ops once `world.tick ≥ gate_tick`, and no timed tasks are scheduled; the bridge cranks each beat. |
| Per-beat `commit_beat` for off-chain rounds | **`commit_intent` / `reveal_intent` / `advance_beat` for every beat of every round** (doc 06 §4.2 now applies to rounds 1–4). `BeatLog` is not needed. |
| Claim: "Rounds 1–3 run on our server and are recorded on-chain" | Claim: **"All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat; agents' strategies are committed and revealed on-chain before each beat runs."** |

## 3. How the program uses intents (new, small)
1. `load_from` the World bytes (intents are untouched, so they're default AUTO in a fresh decode).
2. **Set the intents from the slots' intent records** for the current beat: `w.intents[s] = Intent::from_bytes(rec)` for each agent slot, after `reveal_intent` and `advance_beat`.
3. `step_slice(...)` / `crank` as today. `bot_input` reads `w.intents[slot]` through `Ctx.intent`.
4. `to_bytes` back (intents aren't stored in the World; they live in `InputBuf` intent records).

Agent seats are **bot seats** (`pf::BOT`, tier GOOD, `sf::AGENT`), so the program runs BotBrain on-chain with the agents' strategy. Humans (Ghost Duels, future mixed matches) keep `submit_input`.

## 4. W1 progress (started 25 Nov, `fall-rush-arena` working copy)
- `crates/rush-core/src/bots/intent.rs`:
  - codes (frozen), `Intent {code,arg}` (2-byte wire format);
  - `intent_valid`, `set_intent`, `clear_intents`;
  - `name` / `from_name`;
  - `REGION_DIRS`.
- `World::intents: [Intent; 12]`: not canonical; initialised in `new` / `dec`, cleared in `reset`, untouched by `load_from`.
- `bots::Ctx.intent`, and **Lid Flip intents implemented:**
  - `go_region` (bias toward the region centroid);
  - `hold_ground`;
  - `hunt` (quarry lid bias, no crowd penalty for the quarry, a dive finisher when the quarry is on or next to a lit / warned / open lid);
  - `bait` (lids next to traps near the quarry);
  - `take_shelf` (upper = stay; lower = walk into the nearest open lid to drop).
- **Tests (all green):**
  - every pre-existing test, 76 passed + 2 ignored;
  - **golden vectors byte-identical:** fx / collide / motor / hazard / world / drops `OK` via `rush-sim vectors check`;
  - new tests:
    - `intents_are_not_canonical_state`
    - `intent_validity_by_mode_and_target`
    - `go_region_moves_agents_toward_the_region` (≥ 7/8 seeds)
    - `hunt_closes_distance_to_the_quarry` (≥ 6/8 seeds)
    - `intent_play_is_deterministic`
  - clippy clean.
- **Not yet:**
  - Race / Survival / Skill intents;
  - `sf::AGENT` League rules;
  - `beat_boundary`;
  - WASM rebuild + sBPF parity + CU table, which need the `wasm32` target and Solana tools on Akash's machine (`scripts/p1-check.sh` pattern).

## 5. Updated gateway role (doc 04)
- The gateway **doesn't own the authoritative simulation any more**. It:
  1. hosts the Byte contract and the caster;
  2. collects intents and sends commit / reveal / advance jobs;
  3. **previews** each beat locally with the same `rush-core` (immediate frames for the spectator);
  4. reads the chain World after each beat (`WorldAcc`) and compares `hash()`. A mismatch is a P0 incident and the chain wins.
- Segment beats still apply (`beat_boundary`). The gate is set by `advance_beat(beat, ticks)`, where `ticks` comes from the gateway's preview of the segment length. Make `ticks` a reveal-time argument checked against a max (120 / 240) so the program can't be stalled.

## 6. Throughput check (from the fullchain research)
- One keeper sender lands about 108 transactions per second at 1.4M CU.
- A 12-player Capsule Run tick can take more than one crank (a single player's step up to 866k CU). World v2 skips out / done slots.
- An Arena match has 6 agent seats + 6 bots in round 1, about 160 s of game time in total for rounds 1–3 plus about 75 s for the Final. Even at 3 cranks per tick that's about 21k transactions over a 15–25 min stream: well within budget. Real-time matches already prove 1.0×.

## 7. Repo note
The fullchain work lives in `FallRush` `main` (`6a27a18`, never pushed per the run record). Create `fall-rush-arena` from that commit (or the `blitz-v10-submission` tag once Blitz is submitted). See doc 00 §1.

## 8. Fall Rush sync 1 (2026-11-26): FallRush `main` `d0a7bfe` merged into `arena` (`a003f3b`)
FallRush itself is untouched (fetched read-only; never push back). 64 upstream commits: the harden audit (#12),
input / smoothness / reactive-state client fixes, the 2D live board, Seasons past MagicBlock's commit limit, the
submission README. **`crates/rush-core/src` did not change upstream**, so W1 stands.

| Upstream change | Consequence for the Arena |
|---|---|
| MagicBlock core 2.0: a delegated account without a fee payer commits at most **10 times**; Fall Rush now commits markets / drop queue through the validator's `magic_fee_vault`, paid by the delegated DropQueue PDA (`commit_econ a=1`, `magic::commit_with_fee_vault`, keeper `topup.ts`, `policy.COMMIT_CAP`) | The Arena's long-lived committed accounts (markets, drop queue, ArenaVault) **must** use the fee-vault path + top-up (W4, W3c, W9). `commit_round` (per-match `Match`, ≤ 5 commits) is safe. W3's gated mode commits nothing per beat ✅ |
| Program harden #12: aborted matches never tick; Completed sticky; `submit_input` skips consumed ticks; `round_phase` refreshed at `start_sim` / `start_final`; Qualify refunds when a match ends early | Inherited by the merge; W3 builds gated mode on top. `Arena` / `InputBuf` layouts unchanged, so `program-gated.md` v1 stays valid |
| WASM `rc_hazards` + the live board (`web/app/src/lib/board.ts`, `/live`, `/replay`) | W6's 2D fallback reuses it (doc 18 Phase 4) |
| `packages/chain` `rollup.ts`: 150 ms World polling (the subscription delivered ~1.2 complete ticks/s, gaps to 2.7 s) | W2 reads the chain World by polling / `rollup.ts`, not the subscription |
| Keeper: `policy.ts`, RPC timeouts, `ensureFinal`, `CRANK_GATE` (default off), `FULL_MIN_HUMANS` (default 0) | W4 reuses them; all-agent matches (0 humans) are allowed; `CRANK_GATE` stays off for gated arenas (G-6 skips the real-time gate) |

Verification after the merge: `scripts/p1-check.sh` OK (86 tests, 10/10 vector files native and WASM); program tests
and the sBPF build: see `docs/proof/A1-intents.md` §8. Plan: `docs/arena/18-PHASE-PLAN.md`.
