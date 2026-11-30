# W5 / W7 decisions (house agents, house caster)

Format: `W5-NN | decision | options | evidence | red team's best objection | answer | revisit when`.
Process (2026-11-27): the lead proposed each option with measured evidence; an independent red-team agent read the
code, the A1 proof and the gateway contract and attacked all seven; a separate reviewer agent audited the code. The
lead decided, checked every red-team claim against the code (`arena.rs` caster_score / drama weights, `byte.rs`
caster_act, `frames.rs` event kinds) and changed the code where the objection held. Evidence:
`docs/proof/A5-house-agents.md`.

| # | Decision | Options | Evidence | Red team's best objection | Answer | Revisit when |
|---|---|---|---|---|---|---|
| W5-01 | **Models: `claude-haiku-5-5` (effort low, thinking off) for every seat; `claude-sonnet-5-5` (effort low, `between_tools`) only for the two Professor seats; a re-ask only if the tier's p95 fits before the deadline** | Haiku everywhere; Sonnet for Professor; Opus 5.5 low for Professor | Live: Haiku p50 2.07 s / p95 2.6 s, $0.00017 per 12-seat decision; Sonnet p50 2.6 s / p95 3.9 s, $0.0034. Opus: no measurement (and it cannot turn thinking off) | Sonnet's re-ask (2 × 3.9 s) overruns the 6 s timeout, and Sonnet is ~80 % of the match cost for 17 % of the seats with an unmeasured benefit | Kept Sonnet for the Professor (the "strong" persona is part of the show), **fixed the re-ask** (`reask_min_ms` per tier: no re-ask that cannot fit → AUTO). **[AKASH]**: the quality run uses Haiku in every LLM seat unless you want Sonnet's cost (table §5) | after the quality run, if the Professor seats do not beat Haiku seats |
| W5-02 | **Seat diversity = persona × tier × copy variant (rookie +0.2 / veteran −0.2 flair offset) × ±0.1 seeded jitter; the dial goes into the prompt as a number** | clones; variant flair as absolute values; temperature | `temperature` is rejected by current models; 12 distinct profiles (test) | Absolute variant flair made the Professor rookie "take risks for the show" against his voice; three boldness sentences meant the jitter never reached the LLM | Fixed both: offsets on the persona's own flair, and "Risk dial 0.57 (0 = only safe … 1 = showy …)" in the prompt | when the quality-run logs show whether copies pick differently |
| W5-03 | **Prompt = compact JSON of the full StateView** (nulls / empties dropped, 1 decimal, last 3 radio lines, untrusted text under `*_untrusted`), rules digest with the A1 strength hints | hand-written summary digest | 1,022 uncached tokens on a 12-seat Race view ($0.0001 Haiku); the LLM read lit lids / sweeper lids correctly in the smoke | Raw JSON makes the model rediscover what A1 measured; the scripted arm has the table built in | Partly done already: the digest carries A1 hints ("left escapes most", "strong", "weak", "upper is safer", "CENTER = sweeper hub"). Kept JSON | if the LLM arm does not beat scripted, add a ≤ 80-token "measured odds" line per mode |
| W5-04 | **Memory capsule (runner-kept): rivals' recent intents (esp. aimed at me), my previous thought, the last 5 events naming me or a knockout** | none; model-kept memory | ≤ 1,600 chars (test) | **Unsafe as built**: the raw (unmoderated) thought went back into the next prompt as trusted `my_plan`, so an injected instruction could persist; stale counts; out rivals kept | Fixed: only the moderated thought, under `my_prev_thought_untrusted`; out rivals dropped; counts reset each round. Reviewer: the memory matched event kinds the engine never emits (`bumped_by`) → now on the real kinds, exact seat ids | if the gateway adds a bump event (request R-6) |
| W5-05 | **Caster: every action by rules; the LLM writes only narration lines** — `predict_winner` at the 4th beat of round 3 (score leader), `predict_next_out` after every elimination (lowest rank alive), `call_highlight` knockouts first then falls (≤ every 2nd beat), `focus` on a new leader (held ≥ 6 beats); narration on knockouts, highlight calls, round changes and every 4th beat | LLM picks actions; winner call in round 4 | Rules caster on a full mock match: 178 beats, 0 refused, score 30 | A round-4 winner call can never win the Byte "win" bet (`champion_called` needs round < 4); drama ≥ 0.6 = every fall; LLM-chosen actions add nothing a rule cannot; next-out only at ≤ 5 alive wastes 7 calls | Adopted the red team's rule caster; kept LLM narration because the video team needs lines (recorded locally until the gateway has a field, R-5). Cadence: Byte's 400-call budget is the Byte caster's; ours costs ≈ 50 Haiku lines / match ≈ $0.02 | when R-5 lands (lines on stream) |
| W5-06 | **Scripted brain = A1 solid default per mode + a persona tendency rolled once per seat and round, never a move below AUTO in A1** | re-roll every beat; AUTO only | 40-match in-match A/B scripted vs AUTO (20 seeds × swap): scripted share **0.525** of rounds survived (null 0.5), > 0.5 in 24/40, 19/40 champions ⇒ **no measurable edge over AUTO** | A1 measured one intent held for a whole round against AUTO rivals; per-beat flipping and below-AUTO tendencies (bait / hunt 0.07) were never measured | Fixed (per-round roll, `BELOW_AUTO` filter). Honest result: scripted ≈ AUTO; it is a safe fallback and kill switch, not a better player | if a mode-level analysis shows one mode losing (then fall back to AUTO there) |
| W5-07 | **Quality bar redesign: in-match A/B** (arm A on even roster slots, B on odd, swapped on the same seed), metric = arm A's share of the match's rounds survived (the ladder fixes the total), sign test over matches, plus AUTO rate < 10 % and the early-elimination bar | doc 07's "median ≥ 2" (impossible: all-house rounds survived is always `[0,0,0,0,1,1,1,2,2,3,3,4]`) | harness built (`--ab llm,auto [--swap]`), dry-run on scripted (W5-06 row) | LLM replies are not deterministic: paired seeds pair only the deal, the arms interact (rob / draft target across arms), fallbacks contaminate the LLM arm | Accepted: each match is one sample, pre-registered N, intention-to-treat with the source mix per arm reported, a match with `resting` voided, caster scripted during the run. **[AKASH]** N = 20 matches (as asked) is underpowered for a small edge; 40 gives a sign test a chance (cost §5) | after the run |

## Requests raised (to Track C / the gateway, to core)

- **R-1 (gateway / W4b):** there is no `plan` intent or plan phase; doc 07 §1 and doc 05 §2 assume one. Either drop it
  from the docs or add it; house agents do not depend on it.
- **R-2 (gateway):** SSE has no resume. Add `Last-Event-ID` / `?from_beat=` replay of `beat_open` / `phase`, and a
  `phase` event on every round change (today only `ended` / `aborted`).
- **R-3 (gateway):** caster priority. Today any number of casters attach (`byte.rs` start). Proposed rule: a caster
  started with `house: true` (service token) yields — its acts return `{error: "a Byte caster is casting"}` — while a
  Byte caster attached in the last 60 s exists.
- **R-4 (gateway):** a HOUSE label for casters (the view and frames show nothing; the callsign "HOUSE CASTER" is our
  only label).
- **R-5 (gateway):** a `line` field (≤ 140 chars, moderated) on the caster act, published in the `t: "caster"`
  frame, so narration reaches the stream.
- **R-6 (gateway / core):** `schema/examples/player-final.json` shows `"bumped_by: house-bolt"`, which the engine
  never emits; either emit a contact event (useful for rival notes and highlights) or fix the example.
- **R-7 (gateway):** `odds` is always `{}` in the caster view; the caster predicts from ranks / scores until it has
  values.
- ~~R-8~~ **withdrawn (2026-11-28): it was a W5 runner bug, not the gateway.** The "late" acts were all extra decisions
  for seats the beat did not open for (alive but not live, e.g. already qualified in Race): the runner's 10 s
  catch-up probe acted for them. The gateway closes beats correctly. Fixed in the runner (acts only for the seats a
  `beat_open` named); those acts never cost a real move, they wasted ≈ 2 % of LLM calls.
- **R-9 (bridge / R5) — root cause found 2026-11-28:** not the lease logic. After each match the bridge's econ step
  `dropq_topup` (a lamports transfer through MagicBlock's ephemeral SPL token program `SPLxh1LV…`) failed forever with
  `Custom: 1`, because the program's global `rent` lamport pool (PDA `4RvdEGaUyChj3AketeBZoY1EotNtPveMFUXL8DVetrAp`, a
  system account with ≈ 13 SOL on devnet) does not exist on a fresh local chain; the next match's `open_markets`
  waits for that step, so its create hit the bridge's create TTL and aborted. R5's dry runs ran one match per stack
  and never saw it. Fix for any local stack (R5's `scripts/a4-r5.sh` too): fund that account after `mb-stack` is up
  (done in `services/house-agents/realchain/batch.sh`). For the bridge (Track D): a top-up that fails for a reason
  that retrying cannot fix should not block the next match's markets forever (alert + skip after N tries).
- **R-10 (gateway / Track C, seen on the local real chain):** `POST /internal/v1/chain-events` answers 422 to the
  bridge's Track F kinds (`MarketsOpened`, `MarketsSettled`; 3 per match in `bridge.log` as `event_refused`): the
  gateway build R5 uses predates them. Accept them (or ack unknown kinds with 200 and ignore) so market state reaches
  the views and frames. Verified fix for R-9 the same batch: 0 top-up retries after both matches settled.
