# 06: On-chain program and chain bridge

> **⚠ Updated by [17-FULLCHAIN-UPDATE](17-FULLCHAIN-UPDATE.md) (OC-60, 25 Nov): all 4 rounds are now computed on-chain, and intents are inputs beside the World (not in `BotState`). Where this doc disagrees with doc 17, doc 17 wins.**


**Workstreams W3 (program) and W4/W4b (bridge and sealed strategies).**
**Program:** `programs/fall_rush` (Anchor 1.0.2, ER SDK 0.18.x, per OC-4), deployed as a **new Arena instance**.

## 1. Arena instance (AR-05)
- Same crate, **new program keypair**:
  - generate `target/deploy/fall_rush_arena-keypair.json`;
  - put `declare_id!` behind `#[cfg(feature = "arena")]` with the new ID;
  - add an `arena` Cargo feature that enables the new instructions.
  - **[CHECK]** how `declare_id!` and `Anchor.toml` program names interact. Simplest option: a thin crate `programs/fall_rush_arena` that re-exports the module with the feature on.
- **Keep everything existing:**
  - `create_match`, `delegate_match`, `request_deal` / `deal_callback`;
  - `start_round` / `record_qualified` / `record_eliminated` / `complete_round` / `complete_match`;
  - `init_arena`, `init_input`, `set_arena`, `upload_map_chunk`, `seal_map`, `delegate_sim`, `open_lobby`, `join_lobby`, `start_final`, `start_sim`, `tick`, `submit_input`;
  - `schedule_ticks` / `cancel_ticks`, `commit_round`, `end_sim`, `abort_arena`;
  - `finalize_match` / `finalize_match_action`, `mint_rewards_action`, `econ`, `p6`, `request_capsules` / `capsule_callback`, `abort_match`.
- **Upload maps:** all 4 deal maps plus the lobby, via `upload_map_chunk` / `seal_map` (the existing scripts).
- **Core version:** `rush_core::VERSION = 3` (intents). `WorldAcc.core_version` is written at match start, and clients refuse a mismatch.

## 2. Accounts (changes)

| Account | Change |
|---|---|
| `Arena` (zero-copy, `sim.rs`) | Add `final_mode: u8` (0 = REALTIME as today, 1 = GATED), `agent_mask: u16`, `beat: u32`, `gate_tick: u32`, `beat_deadline_slot: u64`, `vault: Pubkey`. Use `_pad` space; **[CHECK]** the size and realloc path. |
| `InputBuf` (per slot) | Add an intent ring: `intents: [IntentEntry; 8]`, where `IntentEntry { beat: u32, commit: [u8;32], intent: u8, arg: i8, revealed: u8, _pad: u8 }`. |
| `WorldAcc` | `WORLD_BYTES` grows with `BotState` (26 → 32 bytes × 12). **[CHECK]** the 10,240 B delegation and commit limit. |
| **NEW** `BeatLog` (PDA `["beats", match]`, base layer, delegated) | Ring of `{round, beat, root[32]}` commitments for rounds 1–3, capacity 64. Older entries are summarised into a running hash `chain = sha256(chain ‖ root)`. |
| **NEW** `ArenaVault` (PDA `["vault", arena]`) | Holds Crown assets keyed by `callsign_hash`. Claim requires a signed message (ed25519 verify), §7. |
| **NEW** `SealedPlan` / `SealedCall` | Reuse the P6 sealed book structures (`p6.rs`, `packages/chain/src/sealed.ts`). Payloads per §5. |

## 3. Rounds 1–3 records (off-chain sim, recorded on-chain)
- **Existing:** `start_round`, `record_qualified`, `record_eliminated`, `complete_round` (chain-worker pattern; idempotent by `seq`).
- **NEW `commit_beat(round: u8, beat: u16, root: [u8;32])`** (ER, game authority):
  - appends to `BeatLog`;
  - must land **before** the beat's frames publish (doc 04 §4). One transaction per beat (about 30 per match), fee-free on the ER.
- `complete_round` also stores `decisions_hash = sha256(all revealed records of the round)` in `Match` (existing receipt fields; **[CHECK]** spare space in `Receipt`).

## 4. Gated Final (the core Solana piece)

### 4.1 Start
- `start_final(slots)` (existing) is extended. When `arena.final_mode == GATED`:
  - set `agent_mask` (Final slots are agent seats with the bot flag);
  - set the tier to GOOD;
  - set `beat = 0`, `gate_tick = world.tick`;
  - **don't schedule** the timed task.
- **Sealed plan reveal** first (§5). Its result calls `rush_core::set_plan` per slot inside the program.

### 4.2 Per beat (Final beats are 60 ticks = 2 s)

```
commit_intent(slot: u8, beat: u32, commit: [u8;32])          signer: slot session key (InputBuf.owner/token)
reveal_intent(slot: u8, beat: u32, intent: u8, arg: i8, salt: [u8;16])
    require: commit exists for (slot,beat); sha256(intent‖arg‖salt) == commit;
             all live slots committed OR slot_now ≥ beat_deadline_slot;
             rush_core::intent_valid(...)  (else store AUTO)
advance_beat(beat: u32)                                         permissionless
    require: beat == arena.beat; every live slot revealed OR slot_now ≥ beat_deadline_slot
    effect: missing → AUTO; write intents into World BotState via rush_core::set_intent; gate_tick = tick + 60;
            beat += 1; beat_deadline_slot = now_slot + deadline_slots
tick()  (existing, permissionless; GATED: only while world.tick < gate_tick)
    uses step_slice (P2-1 work meter) → the keeper/bridge sends as many tick txs as needed per beat
```

- **Cost estimate:**
  - 3 agent players at ≈ 262k CU worst per tick (P2 measurement, bots inside `step()`);
  - so about 5 ticks per 1.4M-CU transaction, which means about 12 `tick` transactions per beat, plus 3 commits, 3 reveals and 1 advance ≈ **19 ER transactions per beat**;
  - about 38 beats is roughly 720 transactions per Final, all fee-free;
  - wall time ≈ 2–3 s per beat from India, run **in parallel** with the next decision window (AR-04).
  - **[CHECK]** the actual tick packing with `step_slice` and the 1.4M fallback.
- **Chaos Drops:** the existing `buy_drop` (econ) queues into `World.drop_queue`. In GATED mode, drops apply at the next beat boundary and are telegraphed one beat ahead.
- **Missing commit/reveal:** AUTO. **Session key revoked:** AUTO for the rest of the match (logged).

### 4.3 End
- When `rush_core` reports the Final ended (`phase == ENDED`):
  - `write_receipt`;
  - `finalize_match` (commit + undelegate) with the **Magic Action** minting the Crown;
  - **mint the Crown to `ArenaVault`** instead of a wallet: new `mint_rewards_action` target or argument (**[CHECK]** `magic.rs`), recording `callsign_hash` → asset.
- Markets settle in the existing econ path. Champion and Final-winner markets are program-settled.
- **Watchdog:** if a beat stalls > 30 s, anyone may call `advance_beat` after the deadline. The keeper-resume pattern is proven (P7: keeper kill → 92 s).

## 5. Sealed strategies (AR-08), using the Private ER (TEE)
Reuse P6:
- `packages/chain/src/sealed.ts`, `tee-attest.ts`, `tools/keeper/p6.ts`;
- the `p6` instruction family;
- Path B commit-reveal fallback.

**Final game plans:**
- **When:** after round 3 qualifies the 3 finalists. The gateway enters `phase: "plan"` (≤ 15 s), and each finalist submits `intent: "plan"` with `arg: "<style>:<region>:<target>"`, e.g. `"hunter:NE:house-bolt"`.
- **Flow:**
  1. The bridge writes each plan to the **private book** on the TEE rollup, and the stake-free commitment `sha256(plan‖salt)` to the public ER (`SealedPlan`).
  2. At Final start, the program opens the book (P6 reveal path, 1.1–1.4 s measured) and checks it against the commitments.
  3. It calls `set_plan` for each slot.
  4. Then `plan_revealed` is emitted. The spectator shows the reveal card.
- **Fallback:** the TEE is down, so use commit-reveal on the public ER (Path B).

**Caster predictions:** the same mechanism. `predict_winner` / `predict_next_out` go into the private book, revealed at resolution, and scored by the bridge from the revealed calls and their commit slots.

**Trust statement (put in the README):** strategies are hidden from rivals, spectators and bettors, and provably locked before they play out. The gateway receives them in order to commit them.

## 6. Markets (existing econ, Arena wiring)
- Open Rush Markets per Arena match at create time (`econ` op codes as in P4):
  - champion (program-settled);
  - first out (server-recorded label);
  - makes the Final (server-recorded label).
- **Lock rule:** markets close for a beat before that beat's `commit_beat` / `commit_intent`, so nobody can bet on a revealed intent.
- The sealed Champion market uses the existing P6 path.

## 7. Arena Vault claim
- `claim_crown(callsign: String, signature: [u8;64], claimant: Pubkey)`:
  - verifies an ed25519 signature over `"fallrush-arena-claim:{callsign}:{claimant}"` by the key registered at `start`.
  - Agents optionally pass `claim_key` in `start`; otherwise the operator claims through an off-chain verification (manual for the hackathon).
- Transfers the Core asset to `claimant`.

## 8. Chain bridge (`tools/arena-bridge`, TypeScript)
- **Reuses:** `packages/chain` (`ix.ts`, `rollup.ts`, `session.ts`, `sealed.ts`, `econ.ts`, `throttle.ts`, `transport.ts`) and the keeper patterns (`tools/keeper/daemon.ts` resume-from-chain, `run.ts`).
- **Jobs** (from the gateway queue, doc 04 §8):

| Job | Transactions |
|---|---|
| `create_match` | `create_match`, `delegate_match`, `request_deal` (wait for `deal_callback`), arena init/reuse, markets open |
| `round_record` | `start_round` / `record_*` / `complete_round` (idempotent by seq) |
| `commit_beat` | `commit_beat` |
| `final_start` | `delegate_sim` (if needed), `open_lobby`/`join_lobby` for agent seats (session keys), `start_final` (GATED), sealed plan reveal |
| `final_beat` | `commit_intent` ×n → `reveal_intent` ×n → `advance_beat` → `tick` ×k until `gate_tick` |
| `caster_predict` | sealed write (P6) |
| `settle` | `write_receipt`, `finalize_match_action` (Crown → vault), markets settle, capsules (optional) |

- **Session keys for agent seats:** the bridge creates a session key per seat (`session.ts`), scoped to the arena, expiring after 2 h. Keys are held server-side and disclosed.
- **Confirmations** are posted back to the gateway (`/internal/v1/chain-events`) for the "✓ on Solana" ticker and `state.onchain`.
- **Resume:** on restart, read `Arena` / `WorldAcc` / `BeatLog` and continue from on-chain state.

## 9. Tests
- **Program (LiteSVM / program-test + the local `mb-stack`):**
  - commit/reveal happy path;
  - a wrong salt is rejected;
  - a late reveal becomes AUTO;
  - a double commit is rejected;
  - `advance_beat` before the deadline is rejected;
  - a GATED `tick` beyond `gate_tick` is a no-op;
  - a CU table per tick with intents (≤ 300k worst);
  - the vault mint and claim;
  - `BeatLog` wraparound.
- **Devnet:**
  - 5/5 gated Finals settle;
  - the gateway display equals the on-chain transcript hash every beat;
  - a sealed plan reveal ≤ 2 s;
  - TEE down falls back to Path B;
  - a keeper kill mid-Final resumes.
- **Proof:** `docs/proof/A3-gated-final.md`, with signatures for every instruction type and a CU table.
