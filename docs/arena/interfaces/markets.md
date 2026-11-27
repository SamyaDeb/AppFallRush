# Interface: crowd markets and Chaos Drops for Arena (agent) matches

> **DRAFT v0.2 (2026-11-27), not frozen.** Written from the program as it is on `cp/e-settle` (`2ad8a0a` + proof
> commits; `programs/fall_rush/src/econ.rs`, `p6.rs`, `gate.rs`, `sim.rs`) and the keeper (`tools/keeper/econ.ts`,
> `p6.ts`, `topup.ts`, `policy.ts`). Every rule carries a status:
> - **[exists]**: in the program / code today, with the file it comes from;
> - **[proposed]**: not built; a proposal for the program owner, the bridge or the gateway (exact text in §10);
> - **[AKASH]**: a product decision that is Akash's; the recommendation is marked and built where it is buildable.
>
> **Readers:** the phone (M3 Bet + Chaos, `docs/arena/reviews/MOBILE-REVIEW.md` "Plan gaps"), `/live` web, the W4
> bridge (`tools/arena-bridge`), the gateway (odds / chaos frames). Companion of `program-gated.md` v1.2 (gated beats,
> `drop_cut`, the DropQueue on advance and crank) and `services/arena-gateway/schema/bridge-api.md` v1.2.

Devnet test chips only (RUSH, 6 decimals): no real-money value (OC-2). All amounts below are in micro-RUSH
(`1 RUSH = 1_000_000`).

## 1. Program, build, where things run

| | |
|---|---|
| Program | the Arena build `fall_rush_arena`, **`7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`** (program-gated.md §1). Every PDA below is derived from this ID (none is shared with the live `fall_rush`). [exists] |
| Instructions | two Anchor instructions with a one-signer context and the rest as `remaining_accounts`: **`econ(op: u8, a: u64, b: u64)`** (discriminator `[245,241,86,104,240,125,36,58]`) and **`p6(op: u8, a: u64, b: u64, data: [u8; 32])`** (`[49,80,216,3,131,169,74,12]`). The only declared account is `signer` (writable, signer). IDL: `docs/arena/interfaces/fall_rush_arena.json`. [exists] |
| Where | Markets, the DropQueue and ChipBalances are **delegated to the rollup** (MagicBlock ER): `place_bet`, `buy_drop`, `settle`, `faucet` go to the **ER endpoint**; `init_econ`, `init_chips`, `mint_cashout`, `mint_rewards` go to Solana. [exists] |

## 2. Markets per Arena match

Five `Market` accounts per **arena** (not per match), reused for each match the arena runs: `open_markets` points
them at the new Match. [exists, `econ.rs` `MARKETS = 5`, `market_reset`]

| k | Market | Outcomes (`outcome` = slot 0..11) | Open (program rule, `bet_window`) | Settles from | Label |
|---|---|---|---|---|---|
| 0 | **Champion** | any seat ALIVE or QUALIFIED | from `open_markets` (Match Created / Dealing / Dealt) through rounds 1–3 **including their RUSH beats** (see §5); in round 4 (Final) only until the Final's RUSH tick (`round_phase ≥ RUSH` closes it) | `Match.champion_slot` (the director, on chain) | ◆ program (1) |
| 1 | **FinalWinner** | the 3 finalists (ALIVE in round 4) | from the Final's start (arena RUNNING, World round 4) until the Final's RUSH tick | `Match.champion_slot` | ◆ program (1) |
| 2, 3, 4 | **Qualify(r)**, r = k − 1 | any seat ALIVE | r = 1: before the match starts (Match Created / Dealing / Dealt, `current_round == 0`); r = 2, 3: while round r − 1 is resolved (Match `RoundResolved` = director ROUND_RESULT / INTERMISSION, `current_round == r − 1`) **and ≥ 2 seats alive** | the seats not eliminated in rounds ≤ r (`Match.slots`) | ◆ program (1) in a `start_sim` match (`chain_all`) |

- Gated matches are full on-chain matches (`MATCH_SIM_STARTED`, no `MATCH_FINAL_MODE`): every market above is
  **program-settled** (◆). Nothing in an Arena match is server-recorded. [exists, `sim::chain_all`, `settle`]
- **`final_only` matches** (gated `start_final`, bridge `final_alive`): the World starts at the Final (Match
  `current_round = 4`) with every non-finalist eliminated in round 3. **Qualify(2) and Qualify(3) never open** (their
  windows need round 1 / round 2 resolved, which never happens). Qualify(1) is open before the start, but every seat
  "qualifies" for round 1, so it pays everyone back their stake (pool ÷ winning stake = 1, minus rounding).
  **The phone and `/live` should hide Qualify markets in a `final_only` match** (the create response / `GatedStart`
  does not say which kind it is today; the bridge's match record has `final_alive`). [exists: behaviour; proposed:
  hiding them]
- The doc 09 §2 table's "Makes the Final", "First knocked out" and "Caster calls it" markets **do not exist**; the
  five above are what the program has. [exists]
- A market holds at most **64 bet records** (one per wallet + outcome; repeat bets on the same outcome add up) and a
  bet is at least **1 RUSH** (`MIN_BET`). The 65th distinct (wallet, outcome) fails `MarketFull` 6031. [exists]
- Pool: shared, **0 % fee**; winners split the whole pool pro rata to their stake on winning outcomes, rounded down;
  the dust stays in `Market.vault`. [exists, `owed`]

## 3. Accounts and PDAs (byte layouts, account offsets include the 8-byte discriminator)

PDAs (program = the Arena ID): **`Market` = `["market", [arena_id u8], [k u8]]`** (the arena's *number*, not its key),
**`DropQueue` = `["drops", arena_pubkey]`**, **`ChipBalance` = `["chips", wallet]`**, `Match` = `["match", match_id
16 B]`, `Arena` = `["arena", [id u8]]`, `WorldAcc` = `["world", arena]`. [exists]

### 3.1 `Market`: 3,288 B (8 + 3,280)
| Off | Field | Type | Meaning |
|---|---|---|---|
| 8 | `match_account` | Pubkey | the Match it is open for (bets for another Match fail `MarketClosed`) |
| 40 | `arena` | Pubkey | |
| 72 | `pool` | u64 | total staked this match |
| 80 | `winning_stake` | u64 | stake on winning outcomes (after settle) |
| 88 | `paid_total` | u64 | |
| 96 | `vault` | u64 | rounding dust, cumulative over matches |
| 104 | `stake` | [u64; 12] | stake per outcome (slot) → **the odds source**, §6 |
| 200 | `winners` | u16 | bit mask of winning slots (after settle) |
| 202 | `id` | u8 | arena id |
| 203 | `kind` | u8 | 0 Champion, 1 FinalWinner, 2 Qualify |
| 204 | `round` | u8 | Qualify: r; Champion / FinalWinner: 4 |
| 205 | `status` | u8 | 0 IDLE, 1 OPEN, 2 SETTLED, 3 PAID |
| 206 | `label` | u8 | 0 none, 1 ◆ program, 2 ● authority, 3 refund: Classic fallback, **4 refund: aborted**, **5 refund: no winner** |
| 207 | `n_bets` | u8 | records used (≤ 64) |
| 208 | `n_paid` | u8 | |
| 209 | `refund` | u8 | 1 = every bet gets its stake back |
| 210 | `_pad` | [u8; 6] | `[210]` = P6 sealed state (0 none, 1 pending, 2 done; settle refuses while 1) |
| 216 | `bets` | [Bet; 64] × 48 B | `Bet` = wallet 32 · amount u64 (+32) · outcome u8 (+40) · paid u8 (+41) · pad 6 |

Decoder: `tools/keeper/econ.ts` `decodeMarket` (same offsets). [exists]

### 3.2 `DropQueue`: 416 B (8 + 408)
| Off | Field | Type | Meaning |
|---|---|---|---|
| 8 | `arena` | Pubkey | |
| 40 | `match_account` | Pubkey | the match purchases are for (set by `open_markets`) |
| 72 | `pot` | u64 | chips paid for drops (cumulative; not paid out to anyone) |
| 80 | `spent_total` | u64 | |
| 88 | `last_tick` | u32 | World tick of the last purchase (cooldown) |
| 92 | `count` | u8 | purchases this match (≤ 3) |
| 93 | `_pad` | [u8; 3] | |
| 96 | `buys` | [DropBuy; 8] × 40 B | `DropBuy` = by (wallet) 32 · tick u32 (+32) · kind u8 (+36) · pad 3 |

Decoder: `tools/keeper/econ.ts` `decodeDrops`; the bridge's `/world` gives `drops` (the kinds, hex) and `drop_cut`.
The DropQueue PDA is also the **fee payer of the fee-vault commits** (§9): its lamports above rent are the commit
runway. [exists]

### 3.3 `ChipBalance`: 104 B (8 + 96)
`wallet` 8 · `balance` u64 40 · `faucet_total` 48 · `cashed_out` 56 · `won_total` 64 · `spent_total` 72 ·
`faucet_at` i64 80 · `bets_n` u32 88 · `drops_n` u32 92 · `bump` 96. Created on Solana by the wallet (`econ` op 1
`INIT_CHIPS`, signer = the wallet, pays rent) and delegated (`delegate_sim(6, 0, 0)`); faucet `econ` op 2 gives
1,000 RUSH per 24 h. [exists, `tools/keeper/econ.ts` `ensureChips`]

### 3.4 Arena gate fields the clients read (program-gated.md §2.1)
`drop_cut` u8 at Arena offset **1466** (purchases the running beat may take in), `beat` u32 at 1436, `gate_reached`
u8 at 1433, `reveal_mask` u16 at 1458, `over` u8 at 1560. Proposed for telegraphing: `drop_next` in `_pad0` at
**1467** (§7). [exists / proposed as marked]

## 4. Instructions the phone and `/live` send

All on the **ER**. `signer` = the wallet itself **or** its session key (§4.3). Errors are Anchor custom codes
(`FallRushError`, 6000 + index; IDL).

### 4.1 `place_bet` = `econ(op = 7, a = outcome slot, b = amount)` [exists]
Remaining accounts, in order:
| # | Account | W | |
|---|---|---|---|
| 0 | `ChipBalance` of the **wallet** (`["chips", wallet]`) | w | |
| 1 | `Market` k (`["market", [arena_id], [k]]`) | w | |
| 2 | `Match` (= `Arena.match_account`) | | |
| 3 | `Arena` | | |
| 4 | `WorldAcc` | | |
| 5 | `SessionTokenV2` | | **only** when the signer is a session key |

Checks in order (`op_place_bet`): session (§4.3) → `Market.match_account == Match` (else `MarketClosed` 6030) →
`Market.arena == Arena`, `World.arena == Arena` (`BadArenaState` 6025) → `bet_window` (§2; `MarketClosed` 6030,
`InvalidSlot` 6005 for an outcome ≥ player count, `SlotNotAlive` 6006) → the debit (`InsufficientChips` 6029, **also
for an amount of 0**) → `add_bet`: `amount ≥ 1 RUSH` (`BetTooSmall` 6032), then the record (`MarketFull` 6031). So
a 0.5 RUSH bet with enough chips is `BetTooSmall`; any bet larger than the balance is `InsufficientChips` first. Effect: the chips leave the balance, `pool` and
`stake[outcome]` grow. A bet cannot be cancelled. `outcome = 255` is a P6 sealed commit (§11).

### 4.2 `buy_drop` = `econ(op = 9, a = kind, b = 0)` [exists]
| # | Account | W |
|---|---|---|
| 0 | `ChipBalance` of the wallet | w |
| 1 | `DropQueue` (`["drops", arena]`) | w |
| 2 | `Arena` | |
| 3 | `WorldAcc` | |
| 4 | `SessionTokenV2` (only for a session signer) | |

Kinds and prices (`rush_core::drops`): **1 Lid Frenzy 50 RUSH, 2 Bumper Rain 40, 3 Wind Gust 30, 4 Sweeper Rush 40**
(Sweeper Rush only from hazard t30 ≥ 600, i.e. 20 s into the RUSH). Checks: Arena RUNNING (`DropClosed` 6035),
`DropQueue.match_account == Arena.match_account` (`DropClosed`), kind 1..4 (`InvalidDrop` 6034), **World round 4
and round phase RUSH** (the Final's RUSH only; `DropClosed`), `count < 3` (`DropCap` 6036), ≥ 150 World ticks
(5 s) since the last purchase (`DropCooldown` 6037), on sale at the current t30 (`DropClosed`), balance
(`InsufficientChips`). Effect: a `DropBuy {by, tick = World.tick, kind}` appended, chips to `pot`. Drops are
**map-wide** (the effect depends only on the hazard seed, the drop index and the tick: never on who bought it or
where anyone is). [exists, `econ::buy_drop`, `drops.rs`]

- In an Arena match **rounds 1–3 have no Chaos Drops** (doc 09 §3 "server-applied in rounds 1–3" belongs to the
  hybrid live game; an Arena match is fully on chain and the program sells drops only in the Final's RUSH). [exists]
- A drop is **not refunded** if the match ends or is aborted before it was ingested (the chips stay in `pot`). [exists;
  AKASH: see §8]

### 4.3 Who may sign: the wallet or a session key [exists, `econ::acts_for`, `lib.rs` `sim_session_check`]
A **session key may sign `place_bet` and `buy_drop`** (and `faucet` and `cashout`) for a wallet when the trailing
account is a `SessionTokenV2` (owner = session-keys program `KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5`, v3.1.1) with:
`target_program == the Arena program ID`, `session_signer == signer`, `authority == ChipBalance.wallet`, address =
PDA `["session_token_v2", program_id, signer, wallet]` of the session-keys program, and not expired
(`now < valid_until`). Else `SessionInvalid` 6027. Without a token the signer must be the wallet (`Unauthorized` 6000).

What the phone must know:
- **The token has no scope and no spending cap.** Any valid token for the Arena program can spend the wallet's whole
  chip balance on bets and drops, claim the faucet and cash out (`cashout` sends chips to the wallet's *own* RUSH
  account, never elsewhere). A stolen session key cannot move chips to another wallet directly, but it can lose them
  in markets (including into a market where an accomplice holds the winning side). Recommend short `valid_until`
  (the match length) and the in-app revoke (MOBILE-REVIEW S9). [exists; a per-token cap is proposed in §10.4]
- The same token type is what `join_lobby` uses for human seats; Arena agent seats use custodial seat keys (CP-03),
  not tokens. A phone bettor's token does not seat it anywhere (gated arenas refuse humans, P8).
- The ChipBalance must exist and be delegated first (wallet-signed `INIT_CHIPS` on Solana, once per wallet).

### 4.4 Read-only helpers for clients
- Balance: `ChipBalance.balance` (offset 40) on the ER.
- Open markets: `Market.status == 1 && Market.match_account == Arena.match_account`; the window itself is the §2 rule
  (the client can show it, the program enforces it).

## 5. Bet windows in a gated match (the "close before a beat's commits" question)

**What exists:** the windows of §2, by Match / World state only (never a clock, never the keeper's choice). Qualify
windows lie wholly outside RUSH (round result / intermission) and FinalWinner closes at the Final's RUSH tick, so no
decision of an agent happens while they are open. **Champion is the gap:** in a gated `start_sim` match it stays open
through every RUSH beat of rounds 1–3.

Why that matters in gated mode: a beat's outcome is a pure function of the gate World and the revealed intents
(program-gated.md §6; the gateway's preview is exact). Reveals are public as they land and they can land **before**
the chain has run the beat (pipelining: reveals open as soon as every eligible seat committed). So while beat *b* runs
on chain, anyone with rush-core can compute its end, e.g. a seat about to be knocked out, faster than the cranks reach
it, and bet against that seat with Champion still open. That is past-posting in a pari-mutuel pool (it dilutes the
bettors who had no such information).

**[proposed, program; AKASH confirms]** On a GATED arena, Champion bets (and sealed Champion commits) are refused while
the World is in RUSH, and in COUNTDOWN once the open beat's reveals can be public (the beat that starts the RUSH is
decided then); exact patch §10.1, live-build neutral. Champion then opens between rounds (intro, results,
intermission, COUNTDOWN before any reveal), where no intent matters, and closes for good at the Final's RUSH as today. Qualify / FinalWinner are unchanged. The realtime (human) game is not affected
(the rule reads the arena's `gate_mode`).

Alternative considered: accept bets only at a gate before the open beat's first reveal (`gate_reached == 1 &&
reveal_mask == 0`). Rejected as the default: with the bridge's pipelining the reveals usually land before the gate, so
that window is often empty, and it would need the bridge to delay reveals (slower matches).

**Bridge-side rule today (no program change):** none needed for correctness of the windows above; the bridge cannot
stop a bettor signing directly on the ER. Until §10.1 lands, `/live` and the phone should **hide the Champion bet
button during RUSH** (World `round_phase` = 3) so honest users do not get a worse deal than a bot. [proposed, clients]

## 6. Odds source

- **Exists:** the `Market` account itself (pari-mutuel): for outcome *o*, the payout per RUSH staked if *o* wins is
  `pool / stake[o]` for Champion / FinalWinner (one winner), and for Qualify `pool / Σ stake[winners]` (several
  winners, so the per-outcome number is only an estimate before the round ends). Read `pool` (72) and `stake[12]`
  (104) from the ER; the bets list gives "my bets". Odds move with every bet until the window closes. [exists]
- **Gateway frame:** `frames.md` defines `{"t":"market","odds":{...}}` (read-only), and the gateway's state view has
  `"odds": {}` and `"chaos_queue": []`, **always empty today** (`services/arena-gateway/src/byte.rs`). Nothing in the
  gateway reads Markets yet. [exists: the frame shape; proposed: filling it]
- **[proposed, gateway]** `market` frame v1: `{"t":"market","m":"<match b58>","k":0,"status":1,"pool":"<u64 str>",
  "stake":["<u64 str>" × 12],"label":0,"window":"open|closed"}` per Market, pushed on change (poll the 5 Markets at
  the World poll rate, 150 ms, or on the bridge's `BetPlaced` event, §9.3). The phone can also read the accounts
  directly; the frame is for clients without an RPC.

## 7. Chaos Drops in a gated match: when a drop lands, and the telegraph

**Exists (program-gated.md G-5, `gate.rs`):**
1. A purchase lands in the DropQueue at any time during the Final's RUSH (`count` grows).
2. `advance_beat(B)` (decisions of beat B are closed; beat B starts running) sets `drop_cut = DropQueue.count` (the
   DropQueue PDA is required on every advance, v1.2 P2, so no caller can freeze the cut). `BeatAdvanced.drop_cut` and
   Arena offset 1466 carry it.
3. At beat B's **first tick** (`World.tick == mark_tick`, part 0) the crank enqueues purchases `[queued, drop_cut)`
   into the World with `trigger = tick + 1 + 23` (0.77 s). A crank without the DropQueue at index 21 at that tick is a
   no-op (v1.2 P1), so **no purchase that made the cut can be skipped**; the bridge always passes it.
4. So a drop bought **while beat b runs** (decisions of b + 1 open) is cut at `advance_beat(b + 1)` and lands at beat
   b + 1's first tick, 23 ticks of World telegraph before its effect. Beats continue after the Final's RUSH (result,
   champion, DONE), so a drop bought in the last RUSH beat is still cut and ingested, but its effect then falls after
   the RUSH ended (whether it does anything there is not verified). A drop of an Aborted match is never ingested.
   Bridge test: `tools/arena-bridge/test/markets.test.ts` "Chaos Drop (final_only, the Final RUSH, on_sale) bought
   while beat b runs".

**The gap: "telegraphed one beat ahead" (doc 09 §3) does not exist.** Agents decide beat b + 1 during its decision
window, which overlaps beat b's running time. A purchase can land after some or all seats have committed for b + 1
and still make b + 1's cut. The only warning is the World telegraph (23 ticks, inside beat b + 1): agents cannot plan
around it, and the gateway sends no `chaos_incoming` event (none exists in `services/arena-gateway/src`).

**[proposed, program; exact patch §10.2] One-beat lag:** `advance_beat(B)` takes in only the purchases that were
already **announced at the previous advance**: `drop_cut = drop_next; drop_next = DropQueue.count` (new byte
`drop_next` in `_pad0`, Arena offset 1467; no offset moves, event layouts unchanged). Then:
- a drop bought while beat b runs is **announced** at `advance_beat(b + 1)` (`drop_next` > `drop_cut`; the
  DropQueue shows the kind) and **lands at beat b + 2's first tick**;
- the decision window of b + 2 opens at that same advance, so every agent decides b + 2 knowing the drop is coming;
- the gateway puts `"chaos_incoming: <kind name> next beat"` into the StateView `events` of the seats and the
  spectator banner from `drop_next > drop_cut` (or `count > drop_cut` before the patch, labelled "may land next beat
  or the one after"). [proposed, gateway]
- the bridge's `/world` gains `drop_next` (v1.2 extra, a v1.1 reader ignores it). [proposed, bridge; built behind the
  layout read when the program has it]
- Determinism (§6 of program-gated.md) is unchanged: the gateway takes `drop_cut` from the chain at advance as today.

**How the spectator / phone learns a drop today** (no change needed for any of these): (a) the DropQueue account
(`count`, `buys[i].kind`): bought, not yet in the World if `i ≥ drop_cut`; (b) `BeatAdvanced.drop_cut` / Arena 1466:
fixed for the running beat; (c) the World's `drop_queue` entries (kind, arg, trigger tick): 23 ticks before the
effect. The bridge reports purchases it sees to the gateway as `DropBought` events (§9.3).

## 8. Refunds: aborted matches, early end, no winner

| Case | Rule | Status |
|---|---|---|
| **Match Aborted** (stuck verdict, VRF timeout, lobby TTL, gateway P0) | every market of the match settles with `label = 4` (aborted), `refund = 1`: **every stake back in full**. Requires the Match to still be on the rollup (settle reads it). **Nothing in the program forces settle-before-finalize for an Aborted match** (`finalize_match` needs the receipt only for a Completed one): it is the bridge's ordering (settle all 5 → receipt → finalize, program-gated.md §14 Q4) that protects the refunds. Another caller who finalizes an Aborted match first leaves its stakes to a settle against an undelegated Match (not tested). | exists (`econ::settle`), **[AKASH] recommended and built: keep it** |
| **Early end, Qualify(r)** (harden #12): the match is Completed before round r was played (a champion crowned when ≤ 1 seat was alive) | Qualify(r) settles `label = 5` (no winner), `refund = 1`: every stake back | exists (`settle`, `Completed && current_round < r`) |
| **No winning stake** (nobody backed a winning outcome) | `refund = 1`, label 5: every stake back | exists |
| Qualify(r) for r ≥ 2 never opened (≤ 1 alive) | nothing to refund (no bets possible) | exists (`bet_window`) |
| Champion / FinalWinner, Classic fallback | refund, label 3 (not reachable in a gated match: `chain_final` is always true there) | exists |
| **Chaos Drop chips** on an aborted match, or a drop bought but never ingested | **not refunded** (chips stay in `DropQueue.pot`) | exists. **[AKASH]** recommendation: accept for devnet (drops are cheap, bought only during the Final's RUSH, and the pot is a disclosed sink), and disclose it on the buy sheet ("a drop bought in the last seconds may not land"). A refund needs a new program op (§10.3, not built). |
| Market maker ("mm") seed bets | ordinary bets: refunded or paid by the same rules | exists |

Payout: `settle` (`econ` op 8) is permissionless and idempotent: `[market (w), match, chips… (w)]` settles once and
pays every unpaid bet of the listed wallets; repeat with the next wallets until `status == PAID`. A market with no bet
goes straight to PAID. `write_receipt` (op 10) refuses until every market of the match is PAID (`ReceiptNotReady`
6038), and on the W3c build `finalize_match` refuses a Completed GATED match without the receipt, so **a Completed
Arena match cannot leave the rollup with an unpaid winner**. [exists]

## 9. Lifecycle per Arena match (what the bridge does)

### 9.1 Once per arena (Solana, game authority) [exists: keeper `setupEcon`; bridge: built, §12]
`econ` op 5 `INIT_ECON(a = arena id, b = k)` for k = 0..4 (Markets) and k = 5 (DropQueue): accounts `[config, arena,
target (w), system]`; then `delegate_sim(4, id, k)` (Market) / `delegate_sim(5, id, 0)` (DropQueue) with the
validator as remaining account. **Required on the W3c build** even when nobody bets: `write_receipt` needs the
DropQueue + 5 Markets, and `finalize_match` needs the receipt for a Completed gated match (program-gated.md §12).

### 9.2 Per match (ER, arena authority) [exists: program; bridge: built, §12]
1. `open_lobby` (the arena points at the new Match).
2. **`econ` op 6 `OPEN_MARKETS`**: `[arena, drop_queue (w), market 0..4 (w), match (w)]`, signer = `Arena.authority`.
   Resets the 5 Markets for this Match (each must be IDLE / PAID / empty, else `MarketBusy` 6033), points the
   DropQueue at it (count 0), sets `MATCH_ECON` (0x80) on the Match. Must come before `start_sim`, or Qualify(1)
   never opens.
3. `request_deal` → `set_gate` → `join_agent` × n → (optional pre-start bet hold, [AKASH] default 0 s) → `start_sim`.
4. The match runs (bets and drops by the crowd, signed by their wallets / session keys, not by the bridge).
5. End: `end_sim` (Completed) **or** the abort transaction. Then for k = 0..4: `settle` + pay (batches of 12
   ChipBalances, idempotent) until PAID. Then `write_receipt` (`[match (w), arena, world, drop_queue, market 0..4,
   map 0..4]`). Then `finalize_match`. An Aborted Match also settles (refunds) first, then finalizes (its receipt is
   optional; the bridge writes it when it can).
6. **Commit the long-lived accounts through the fee vault** (§9.4), and top up the DropQueue when its runway is low.

### 9.3 Bridge → gateway events added by this interface [built in the bridge, §12; proposed for bridge-api v1.3 (the gateway does not accept them yet)]
```json
{"kind":"MarketsOpened","m":{…},"tx":"<sig>","markets":["<b58>" × 5],"drop_queue":"<b58>"}
{"kind":"DropBought","m":{…},"index":0,"kind_id":2,"by":"<b58>","tick":5123,"beat_seen":41}
{"kind":"MarketsSettled","m":{…},"markets":[{"k":0,"status":3,"label":1,"refund":0,"winners":8,"pool":"…","winning_stake":"…","bets":3}…],"txs":["<sig>"…]}
{"kind":"EconCommitted","m":{…},"txs":["<sig>" × 6],"topup":"<sig or empty>","accounts":["<b58>" × 6]}
```
`DropBought` comes from the DropQueue as the bridge polls it (any buyer); `BeatAdvanced.drop_cut` already says which
beat takes it in. A v1.2 gateway answers `422` for unknown kinds; the bridge logs and drops them.

### 9.4 MagicBlock commits of the econ accounts (doc 17 §8) [exists: program + keeper; bridge: built, §12]
- The 5 Markets and the DropQueue are **delegated for the arena's whole life**. A delegated account without a fee
  payer commits at most 10 times, so they are committed **only** through the fee vault: `p6` op 16 `COMMIT_ECON` with
  **`a = 1`**: `[account (w)…, drop_queue payer (w), magic_context (w), magic_fee_vault (w), magic_program]`, the
  DropQueue PDA signing as the payer (`magic::commit_with_fee_vault`); `magic_fee_vault` = `["magic-fee-vault",
  validator]` of the delegation program. One account per transaction (keeper `COMMIT_PER = 1`: the validator refuses
  an intent whose base transaction would not fit); 6 commits per match. `a = 0` is never used by Arena code.
- Cost (policy.ts, MagicBlock docs re-read 2026-11-27): commits 1–25 of an account have no live fee; from the 26th,
  1,000,000 lamports per committed account per commit, taken from the DropQueue's lamports. **Top-up:** when the
  DropQueue holds fewer than 3 matches of fees above rent (6 × 1,000,000 per match), the game authority sends 12
  matches' worth from Solana with the Ephemeral SPL Token lamports-delegated transfer (`topup.ts`, ix 20), never
  dropping the wallet under 0.5 SOL (`policy.dropqTopup`).
- Why commit at all: Seasons (`record_season` reads the committed copies on Solana) and an auditable Solana copy of
  each match's markets. The match result itself is in the Match (≤ 5 sponsored commits, safe). [exists]
- Per match the bridge logs every commit signature (`EconCommitted.txs`, the WAL `life:<m>:commit_econ:<i>`).

## 10. Program proposals (exact; not built; B / the lead apply them)

### 10.1 Champion locked on a GATED arena while the next beat's outcome can be known (§5)
Live-build neutral, like `lib.rs:842` and `econ.rs:1058`: no line of the live-compiled `econ.rs` / `p6.rs` is
inserted or moved; each hook is appended to an existing line behind `#[cfg(feature = "arena")]`, and the logic lives in
`gate.rs` (Arena build only). The rule: on a GATED arena a Champion bet (or sealed Champion commit) is refused when
the World is in RUSH, **or** in COUNTDOWN while the open beat's intents can already be public (its reveals are open: a
reveal landed, every eligible seat committed, or the deadline passed), because the beat that starts the RUSH is decided
then. Intro, results and intermission beats stay open (no intent matters there).
```rust
// gate.rs (new, Arena build only)
/// markets.md 10.1: Champion closed on a GATED arena while the next beat's outcome can be known.
pub fn bet_lock(arena: &AccountInfo, mk: &crate::econ::Market, w: &sim::WorldAcc) -> Result<()> {
    if mk.kind != crate::econ::mkind::CHAMPION { return Ok(()); }
    let Some(g) = read_gate(arena) else { return Ok(()) };
    if g.gate_mode != 1 { return Ok(()); }
    use rush_core::rules::phase::{COUNTDOWN, RUSH};
    let reveals_public = g.reveal_mask != 0 || (g.elig_mask != 0 && g.commit_mask & g.elig_mask == g.elig_mask) || Clock::get()?.slot >= g.beat_deadline_slot;
    require!(!(w.round_phase == RUSH || (w.round_phase == COUNTDOWN && reveals_public)), crate::errors::FallRushError::MarketClosed);
    Ok(())
}
```
Hooks, each appended to an existing line (the line's text before the hook is unchanged):
- `econ.rs:940` `    bet_window(&mk, &m, f, outcome)?;` → append ` #[cfg(feature = "arena")] crate::gate::bet_lock(arena_i, &mk, &w)?; // markets.md 10.1`
- `p6.rs:515` `    econ::bet_window(&mk, &m, f, 255)?;` → append ` #[cfg(feature = "arena")] crate::gate::bet_lock(arena_i, &mk, &w)?;`
- `p6.rs:589` `    Ok(econ::bet_window(mk, m, f, 255).is_err())` → prefix on the same line
  `#[cfg(feature = "arena")] if crate::gate::bet_lock(arena_i, mk, &w).is_err() { return Ok(true); } ` (the same
  statement-attribute form as `econ.rs:1076`).

`FinalView` and `bet_window` are untouched (their unit tests at `econ.rs:1233-1239` stay valid); the live `.so` is
byte-identical (check with the A3 §2 identity script). Test (`tests/gated.rs`, B owns it): gated `start_sim`; a
Champion bet at the round-1 intro gate (no commit yet) succeeds; after every eligible seat committed in COUNTDOWN it
fails 6030; at the first RUSH gate it fails 6030; at the round-1 result it succeeds; Qualify(2) in the intermission
succeeds; a sealed Champion commit (p6 op 3) in RUSH fails 6030; a realtime arena's Champion bet in RUSH still succeeds.

### 10.2 One-beat drop telegraph (§7)
`gate.rs` `ArenaGate`: rename `_pad0: u8` to `drop_next: u8` (offset 1467; size 192 unchanged). `open_first_beat`:
`g.drop_next = 0` next to `g.drop_cut = 0`. `advance_beat`, the cut block:
```rust
let mut cut = g.drop_cut;
let mut next = g.drop_next;
if let Some(dq) = sim::zero_copy_ref::<crate::econ::DropQueue>(&rem[MAP_SLOTS + N]) {
    if dq.arena == ainfo.key() && dq.match_account == a.match_account {
        cut = next.min(dq.count); // only what was announced at the previous advance
        next = dq.count;          // announced now: lands at the next beat's first tick
    }
}
// … in with_gate_mut: g.drop_cut = cut; g.drop_next = next;
```
The tick side is unchanged (it ingests up to `drop_cut`; P1 still applies). `BeatAdvanced` keeps its frozen layout
(`drop_cut` = the cut); readers take `drop_next` from Arena 1467. Gateway preview: unchanged (it reads `drop_cut`).
Test: `final_only` match, buy a drop while beat b runs; `advance(b+1)`: `drop_cut` unchanged, `drop_next = 1`, the
World has no new drop at b+1's first tick; `advance(b+2)`: `drop_cut = 1`, the drop is in the World at b+2's first tick
with trigger `+24`; a crank at that tick without the DropQueue is the `BAD_ACCOUNTS` no-op. The existing
`v12_drops_need_the_drop_queue_and_a_writable_match` must be updated (it expects the cut at the next advance).
Cost to accept: a drop then lands two beats after its purchase instead of one, so a drop bought in the last two RUSH
beats of the Final takes effect after the RUSH ended (today: only one bought in the last RUSH beat).
**Alternative to a refund (§10.3): a buy cut-off.** Refuse purchases that can no longer land in RUSH. An exact cut-off
is not computable (the RUSH ends when the race does, not at a known tick); the program can refuse what it knows is
too late: on a GATED arena, `buy_drop` also requires `Arena.over == 0` and `Arena.mark_phase == RUSH` (the running beat
started in RUSH) and, with 10.2, refuses while `drop_next > drop_cut` already holds an announced drop that has not
landed (one in flight at a time). A buy that passes can still fall after the RUSH in the last beats; the buy sheet
says so.

### 10.3 Drop refund (only if Akash wants one; §8)
New `econ` op 12 `REFUND_DROPS` (permissionless, `[drop_queue (w), match, chips… (w)]`): when the Match is Aborted or
Completed and `DropQueue.match_account == match`, credit `PRICE_RUSH[kind]` back to each `buys[i].by` for `i ≥
ingested` (needs a per-buy `refunded` flag: `DropBuy._pad[0]`). Not specified further until decided.

### 10.4 Per-token spending cap (only if wanted; §4.3)
Not possible without a program-side record per token (SessionTokenV2 has no amount field). Would need a small PDA
`["spend", token]` with a cap set by the wallet. Not proposed for M3; listed for completeness.

## 11. Sealed Champion bets (P6) in Arena
The program has sealed Champion bets (`outcome = 255` commits into the arena's `SealedEscrow`, Private ER book or
commit-reveal; `p6` ops 1–9) [exists]. They are **not wired into Arena matches and unreachable for phones today**:
`p6` op 3 `COMMIT` needs an escrow that the game authority opened for the match (op 2 `ESCROW_OPEN`), and the bridge
never opens one, so a phone's sealed commit fails (`SealedState` 6042) and cannot leave a market `PENDING`. If an
escrow were opened and not finished, `Market[210] = PENDING` would block that market's settle (`SealedPending` 6040)
and the bridge would stop in `markets_pending`. **The phone must not offer sealed bets on Arena matches.** [exists:
the gating; proposed: out of scope for M3]

## 12. What the bridge implements (cp/f-markets) [exists in the bridge; not run against a validator yet]
- `tools/arena-bridge/src/markets.ts`: `econ` / `p6` builders (open_markets, place_bet, buy_drop, settle,
  write_receipt, commit_econ a = 1, init_econ), the Market / DropQueue decoders (§3), the settle plan (unique unpaid
  wallets, 12 per transaction; one call for an empty market), `owed` / `odds`, the top-up rule and the Ephemeral SPL
  transfer (same encoding and numbers as `tools/keeper/topup.ts` / `policy.ts`, re-stated because the keeper's
  modules open their RPC connections at import).
- `tools/arena-bridge/src/crowd.ts` + hooks in `bridge.ts`: `open_markets` at create right after `open_lobby`
  (idempotent: skipped when the Match has MATCH_ECON and the DropQueue points at it), `MarketsOpened`; an optional
  pre-start hold `betHoldMs` (**[AKASH]**, default 0: with 0, Qualify(1) is open only for the few seconds of the
  deal); `DropBought` per purchase from the poller's DropQueue read; at the end (completed **or** aborted) every
  market settled + paid, `MarketsSettled`, then `write_receipt`, then `finalize_match`; after the final state the
  top-up check and 6 fee-vault commits (one account per transaction), `EconCommitted`, all signatures in the WAL
  (`life:<m>:settle:<k>:…`, `write_receipt`, `dropq_topup`, `commit_econ:<i>`). A market that cannot settle (P6
  sealed commits pending) leaves the match in `markets_pending` (no finalize).
- The econ commits are their own WAL'd step: the final state is written with `econPending`, the step ends with
  `econDone`; it runs in the background after the lease is released, is retried until done, is resumed after a
  restart (and a finished match with `econPending` is not compacted away), and the arena's next `open_markets` waits
  for it (up to 20 s, then 503: the gateway retries). Each step checks the WAL first: a landed top-up or commit is not
  sent again; a top-up signature without a status is not re-sent for 90 s (it may still land), and the amount is
  recomputed from the DropQueue's live balance; rent uses the account's real data length (416 B).
- `MarketsSettled.txs` lists every settle signature of the match in the WAL, including a run before a restart.
- **Found while building:** on the W3c build a Completed GATED match cannot finalize without the receipt, even when
  it has no markets; the bridge before this change never wrote it. It now writes the receipt whenever the Match has
  MATCH_ECON **or** (W3c) is Completed. A W3c arena whose econ accounts were never created cannot finish a Completed
  match at all (write_receipt needs them): `init_econ` for every pooled arena is a deployment requirement.
- Config: `markets` (default on), `betHoldMs` (0), `econCommit` (on), `topup` (on).
- Tests (`tools/arena-bridge/test/markets.test.ts`, emulator `src/emulator/econ.ts` porting econ.rs settle / owed /
  payout / bet_window / buy_drop and the G-5 + P1 ingestion): settlement from results with hand-computed payouts,
  abort refund, early-end refund, the drop of beat b at beat b + 1's first tick, the no-op crank without the
  DropQueue, session-key bets and their refusals, instruction shapes.

## Changelog
- v0.1 (2026-11-27): draft from `cp/e-settle`.
- v0.2 (2026-11-27): §12 filled in with what the bridge builds and tests; the W3c receipt finding; event shapes.
  Review fixes: §4.1 check order (debit before BetTooSmall), §2 final_only Qualify(2)/(3) never open, §7 last-beat
  wording, §8 the abort ordering is the bridge's, §10.1 rewritten live-build neutral and also locking COUNTDOWN with
  public reveals, §10.2 cost + buy cut-off alternative, §11 sealed path unreachable for phones.
