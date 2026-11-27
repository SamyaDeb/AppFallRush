# A2 — Arena gateway (W2), 2026-11-25

Workstream W2 (`docs/arena/04-ARENA-GATEWAY.md`, as redefined by doc 17 §5), built against the frozen W3 interface
`docs/arena/interfaces/program-gated.md` **v1**. Local only, on the 8 GB M2 Air. **Rebased onto `arena` `f2b9f68` (W1 + D-A1-1…4) on 2026-11-25** (§5). Nothing deployed; the live program,
arenas 2/3, the keepers and fallrush.fun untouched. Branch `arena-w2` (worktree `../fall-rush-arena-w2`).

## 0. Milestones

| Milestone | State |
|---|---|
| **W2-0** interface freeze: StateView schema, frame stream, internal API, `ChainBridge` + mock | **done** (this doc) |
| W2a Final-only world, house seats, preview, frame stream, `/replay` | **done** (§8) |
| W2b all 4 rounds, League, deadlines, persistence + restart, Chaos Drops, load | **done** (§9) |
| W2c Byte contract endpoints, caster seat (mocks for [ASK BYTE]) | **done** (§10) |
| W2d bridge job contract + client + contract suite for W4 | **done** (§11) |
| Phase 1 review fixes G1–G7, C2; bridge-api v1.2 | **done** (§15) |

## 1. Design (W2-0)

- **Own Cargo workspace** in `services/arena-gateway`, `rush-core` by path. Reason: `crates/` is rush-core's frozen
  workspace (lock file, sim-tuned release profile); the service's dependencies would churn it.
- **Chain-exact engine** (`src/sim.rs`): every tick = `needs_map` → `load_round`, then `step_slice` from part 0
  until it returns 0 with a fresh `Scene` per call (the program's one-execution shape, as `rc_step_chain`); never
  `world::step`. A real SHA-256 hasher (the director hashes the transcript, deal, bot tiers and hazard seeds).
  Intents are set raw into `w.intents` before every tick and after every reload.
- **The program's beat rule** (program-gated.md §4 G-1, §6): the whole match is cut into beats; a beat runs until a
  completed tick where `beat_boundary` holds. At a gate: `live = agent ∧ alive ∧ simulates` in RUSH (else none);
  `cur_intents` = a live seat's revealed intent if `intent_valid` on the gate World, else AUTO (`Sim::gate`).
- **Commitment** = program-gated.md §3 exactly (111-byte preimage). **Salts** = `HMAC-SHA256(ARENA_SALT_KEY,
  "fallrush-arena-salt-v1" ‖ arena ‖ match ‖ slot ‖ beat)[..16]` (decision 4): unpredictable without the key, nothing
  secret stored before the reveal, a restart can still reveal.
- **Beat driver** (`src/beat.rs`): validate (missing / invalid = AUTO, decision 1) → commit for the chain's
  `elig_mask` → reveal → `advance` (on `DecisionOpen`: wait for the deadline, then advance) → preview → `await_gate`
  → refuse core version ≠ 3, compare intents, gate tick and `World::hash()`; a mismatch is P0 and the preview reloads
  from the chain bytes.
- **Frames go out at `advance`** (decision 5): that is when the chain fixes the beat's intents, and the preview is
  computed with the same rule, so frames are not held back by the ≈ 2–3 s of cranks.
- **Transport:** WebSocket for spectators (`/v1/watch`; docs 04/08 and the W6 jslib assume it, one socket, resume by
  beat); SSE for the internal house-agent events (doc 07).
- **StateView** (`schema/stateview.json`): doc 04 §6 + `view`, `is_you` / `out` for Byte's roster, `legal_intents`
  as `{name, arg_kind}`, `onchain.beat` progress, a caster view (doc 05 §5). `gaps_ahead[].risky` dropped (a
  judgement, AR-10). A test bans risk / suggestion / credential-like property names anywhere in the schema.

## 2. [CHECK] results (doc vs code)

| # | Item | Result |
|---|---|---|
| 1 | rush-core builds for a std host binary (doc 04 §1) | ✅ path dependency, zero deps |
| 2 | Preview must use `step_slice` like the chain | ✅ as `tick_inner` / `chain_part`; budget-independent (2000 = 6000 over full matches) |
| 3 | The hasher | ⚠ the director calls `sha256`; `NoHasher` (zeros) would diverge silently. Real SHA-256 used |
| 4 | Agent seat set-up | ✅ `make_agent_seat` after `start_match` = tier GOOD + `set_league` (3/3 seeds); **before** `start_match` it is wrong (`start_match` rewrites bot tiers). Gateway uses §6.1's tier GOOD + `set_league` |
| 5 | Intents left set outside RUSH | ✅ no effect (3 full matches, same end hash) |
| 6 | "Final beats are always 60 ticks" (brief) | ✗ the round's last beat ends on the phase change: 56 / 51 / 28 ticks (seeds 1–3). Moot under G-1 (the program ends beats) |
| 7 | Doc 04 §7 yaw `u16` | ✗ `MotorState.yaw` is `u8` (yaw256); `frames.md` uses u8 |
| 8 | Doc 04 §4 missing = keep previous | ✗ vs AR-01 / the chain (AUTO). AUTO (decision 1) |
| 9 | Doc 04 §4 / 06 §3 `commit_beat` + BeatLog | superseded by doc 17 and program-gated.md (per-seat commit / reveal / advance every beat) |
| 10 | Doc 06 §4.2 commitment `sha256(intent‖arg‖salt)` | superseded by program-gated.md §3 (binds arena, match, slot, beat) |
| 11 | `ARENA_MIN_AGENTS = 3` with the League | ✗ below the director's minimum roster (`MIN_PLAYERS = 4`). After D-A1-1 every seat is an agent; empty seats are filled by `ARENA_SEAT_FILL` (default `house`). `ARENA_MIN_AGENTS` default 6, refused < 4 (W2-D-09). The old "always 6 agent seats" is dropped (W2-D-06) |
| 12 | Doc 03 `intent_valid(mode, intent, arg, w, slot)` | wording: the code is `intent_valid(w, slot, Intent)` |
| 13 | Doc 17 §5 `advance_beat(beat, ticks)` | superseded by G-1: no `ticks`, the program ends beats with `beat_boundary` |
| 14 | `elig_mask` (program-gated.md §2.1) | ⚠ refreshed at `advance(b − 1)` from the World where `b − 1` starts, so one beat stale; a seat knocked out in `b − 1` must still commit for `b` or reveals wait for the deadline. The driver commits for the chain's mask |
| 15 | After DONE | ⚠ the gated beat keeps stepping to `beat_boundary` after the director reaches DONE (seed 1: DONE at 10,089, gate at 10,147); preview does the same. Flagged to W3 |

## 3. Tests (`cargo test` in `services/arena-gateway`, all green, clippy `-D warnings` clean)

| Test | What it proves |
|---|---|
| `chain::all_agent_league_preview_equals_chain_every_beat` | 4 full **all-agent** League matches (seeds 1–4, 12 agent seats, the split-check intent schedule): preview = mock chain **every beat**; the World at DONE = an independent copy of split-check's loop **and** the `rush-sim` CLI's numbers (§5) |
| `chain::mixed_roster_league_preview_equals_chain_every_beat` | the 6 agents + 6 bots roster still works (League ladder `[5, 4, 3, 1]`) |
| `chain::v1_1_rules_are_the_default_and_a_v1_elig_mask_still_works` | program-gated.md v1.1: `elig_mask` = agent ∧ alive at every gate, the last beat ends at the DONE tick (World = split-check's DONE World), `advance` after DONE = `MatchOver`; a v1 stale `elig_mask` still verified |
| `chain::replay_from_intent_log_is_byte_exact` | seed + setup + applied intents per beat → same start ticks, beat lengths, hashes, final bytes |
| `chain::chain_mismatch_is_p0_and_the_chain_wins` | a diverged chain World at beat 40 → exactly one P0, reload, every later beat verified, final bytes = chain |
| `chain::failed_reveal_and_invalid_intent_play_auto_on_both_sides` | wrong-mode, self-target, out-of-range, missing, and a reveal that never lands → AUTO on chain and preview (`auto_mask`), deadline path |
| `chain::mock_enforces_the_program_rules` | `WrongBeat`, `SlotOut`, `AlreadyCommitted`, `RevealNotOpen`, `NoCommit`, `BadRevealHash` (salt, values), `AlreadyRevealed`, `DecisionOpen`, `CommitClosed`, error codes |
| `roster::*` | D-A1-1 fill: `house` → 12 agents for 0–12 joined; `mixed` → house to `ARENA_MIN_AGENTS`, then bots; config refusals |
| `commit::golden_commitment_and_salt` | §3 format; golden values computed independently in Python (hashlib / hmac) |
| `commit::commitment_binds_…`, `salt_key_never_prints` | binding of arena / match / slot / beat / record / salt; the key is never printed or echoed |
| `schema::examples_validate_and_fit` | player (Final, Race) and caster examples validate; ≤ 8 KB |
| `schema::schema_rejects_extras_and_missing_fields` | unknown fields (top level, round facts), missing fields, slot 12, a player field in a caster view |
| `schema::facts_not_answers_and_no_credential_like_names` | AR-10 and doc 04 §6 naming rules over every schema property |
| `intents::*` | names, `""` / `"{{arg}}"` / missing args, readable refusals, legal list per mode, text rendering |
| `secrets::no_secrets_in_gateway_files_logs_or_state` | gitleaks-style scan of the gateway tree (+ `ARENA_SCAN_DIRS` for deployed logs / state) |
| `secrets::the_scanner_catches_planted_secrets` | the scanner finds planted LLM keys, keypair JSON, bearer tokens, env secrets, salt keys in JSON; ignores empty env names |

Load test (12 seats + spectators, N matches in parallel, CPU per beat): W2b, under `scripts/heavy-lock.sh`.
Rough figure from the scratch check: one full 12-seat League match previewed in ≈ 0.16 s on one M2 core.

## 4. Open items

- **[ASK BYTE]** (doc 05 §8) unanswered; W2c mocks them behind traits.
- **W1 decisions in progress** (D-A1-1…4, uncommitted in the main checkout when this was written): they change
  rush-core behaviour (`set_league` ladder, ALL_IN pacing, ROB steal, island trips). W2 rebases onto them once they
  are committed on `arena`; the pinned seed-1 values in `tests/chain.rs` move with them.
- Chaos Drops in the preview (`drop_cut`, G-5): W2b.
- Notes for W3 in `schema/internal-api.md` §4 (`elig_mask` staleness, ticks after DONE).

## 5. Rebase onto `f2b9f68` (W1 decisions D-A1-1…4) and the D-A1-1 fix

- `git rebase arena` (2 commits, no conflicts). rush-core is untouched by W2 (`git diff f2b9f68 -- crates programs` is
  empty).
- **What moved in the pinned tests.** Only the seed-1 match (the W1 decisions change bot and League behaviour; the
  gateway's code did not need a change to stay chain-exact):

  | Pin | Before (`b7ea7a0`, 6 agents + 6 bots) | After (`f2b9f68`) |
  |---|---|---|
  | seed 1, 6 agents + 6 bots: DONE tick, champion, hash | 10,089, slot 1, `8b36ca959ffbd27f` | 9,470, slot 1 (= `rush-sim split-check --agents 6`) |
  | default roster | 6 agents + 6 bots (`0x3F`) | **12 agents (`0xFFF`), D-A1-1** |
  | seed 1, 12 agents | — | 9,449 ticks, slot 1, `8ef9a022db9f26a9`; 175 beats (142 with live seats = split-check's 142) |
  | seeds 2–4, 12 agents | — | 4,684 / slot 1; 10,082 / slot 9; 8,742 / slot 6 (RUSH beats 94 / 149 / 135 = split-check) |

  Source of the numbers: `rush-sim split-check --intents --runs 4 --parts 3 --slice 1000 --agents 12` (and
  `--agents 6`) built from `f2b9f68` on this machine, under `scripts/heavy-lock.sh`; output also says
  `step_slice(1000) = step_slice(6000)` on every tick of every match. The tests additionally replay split-check's loop
  independently (W2-D-12), so a pin can only pass if the gateway, the mock chain and split-check agree.
- **Preview = chain every beat** re-proved on 4 all-agent seeds + the mixed seed, and under the three W3 variants.
- **D-A1-1 in the gateway:** `src/roster.rs` (`fill`), `src/config.rs` (`ARENA_SEAT_FILL`, `ARENA_MIN_AGENTS` ≥ 4).
  Seat ids `house-<persona>`, then `house-<persona>-2` … when more house seats than personas are needed.

## 6. Research: Byte (public sources only; no account, no write endpoint called), 2026-11-25

Sources: **GS** = https://app.bytearena.fun/api/game-spec · **DOCS** = https://bytearena.fun/docs ·
**PR** = https://app.bytearena.fun/pixel-racer/BYTE_GAME.md (a live example manifest) · https://bytearena.fun/llms.txt ·
**STREAM** = the public CSS/JS bundles of https://app.bytearena.fun/stream/<id>. Copies were taken locally for the
recorded mock (W2c). Web/GitHub/X searches found nothing more (GitHub "bytearena" repos are an unrelated project).

| [ASK BYTE] | Answer | Source |
|---|---|---|
| 1 WebGL in capture / headless; watchUrl size | **Unknown.** A headless renderer exists; the iframe is `allow="autoplay; fullscreen"` + `sandbox="allow-scripts allow-same-origin allow-popups allow-forms"` (does not block WebGL). Capture 720p/30 fps/~3 Mbps. No size limit stated | DOCS §09, §04; STREAM |
| 2 Safe zones | Not documented; from CSS: avatar bubble 200×200 at `bottom:20px; left:220px`; ticker full width at `bottom:150px` (20 px font); HUD full width at `bottom:0`; optional cutout avatar `right:12px`, 40vh × 56–72vh; top-centre pill at `top:14px`. Compact layout (≤ 460 px tall or ≤ 720 px wide) differs. `?bare=1` hides overlays | STREAM |
| 3 Caster role | **No per-agent role concept** in the spec; session modes are auto / copilot / manual. A caster = a separate game entry (or actions our server interprets) | GS §9 |
| 4 Spectating after elimination; refresh cost | A run is not over until `finish` matches; **every state read is a call** ("about two calls per move"); no idle polling interval; `lobby.waiting` read on every poll | GS §4, §7 |
| 5 One account, several agents | **Not stated.** Other operators can join a world you opened via `{{world}}` | GS §7 |
| 6 Limits | 400 calls/run, 12 s/call, 64 KB/response, 2 h/run, prose ~2,000 useful chars (truncated at 4,000). **Calls and steps can be raised per game on request**; the others are not said to be | GS §4, §10 |
| 7 Publication | `POST /api/my-games/:id {"publish":"request","note"}`; "we read it, we try it, we decide"; **no review time given**. Unpublished: only your account runs it; not in Live / rankings / Predict; arena link opens for anyone; bets off | GS §13, §4 |
| 8 Points bets with crowd chaos | `win` (from `result.win`), `reach` (max of `path` ≥ `at`, optional `within` minutes), `finish_top` (own roster row once `done`, rank ≤ `at`); ≤ 8 bets, ≤ 6 values; no-verdict runs refunded. **No rule on randomness / map-wide events**; outcomes must not be steerable | GS §14 |
| 9 `say()` | Rate-limited, short, unquantified; keyed by `worldId` | GS §7 |
| 10 watchUrl | Real `frame-ancestors https://app.bytearena.fun` **header**; https; `text/html`; deep links; CORS; no `document.hidden` gating; starts with no click, not audio-dependent. Only that origin documented | GS §6 |
| 11 Preview without account | **No**: `POST /api/my-games/preview` needs an upload token minted at /games (sign-in) | GS §12, llms.txt |
| 12 Variables | `{{callsign}}`, `{{runId}}`, saved vars, action params, `{{world}}` (multi only; empty = create), lobby option names. Pure substitution; a whole-string placeholder keeps its type. A watchUrl with an unsaved variable embeds nothing. Missing optional params: unknown (PR templates them, implying empty) | GS §3, §6; PR |
| 13 Retries / status codes | Byte **may re-send after a timeout**: actions must be idempotent or legibly reject stale moves; `state` side-effect free; a finished run must not 404; errors in words ("a bare 400 is a lost one"). Non-200 handling otherwise unspecified (402 for x402 only) | GS §5; DOCS §07 |

**Spec shape vs doc 05 §2 (to fix in the W2c spec):** action params are `string` (+ `choices`) or `number` —
`choice`/`bool`/`int` exist only in `multi.lobby.options` (booleans as `"string"` with `["true","false"]`); params and
actions take `description`, actions take `terminal: true`; `finish` / `result.win` are `{path, equals:[…]}`,
`result.score` `{path, label ≤ 12 chars}`; add the recommended `state {method, path}`; `multi` also has `join`,
`standings`, `round`, `playUrl` (only `roster.label` required; `arena` without `lobby` is rejected); lobby options
`{name, type:int|choice|bool, label, min, max, default, help, choices}` (≤ 6), `waiting {path, equals}`; bet ids
`[a-z0-9_-]`, `at` an array (≤ 6), `within` minutes, `path` only for `reach`.

**Consequences for the design.** (a) The `/v1/state` route must be declared (Byte reads state each step), so "one
call per decision" is really ~2: the budget for a finalist is ≈ 2 × 70 + spectating. (b) Spectating costs calls:
a `watch` long-poll is required to stay inside 400 (W2c). (c) The caster must be a second game entry (doc 05 §5's
default). (d) Idempotent acts matter: Byte re-sends after a timeout (W2-D-13).

## 7. Research: agent API shape, hosting, LLM latency (2026-11-25)

Provider docs below were read directly; the benchmark papers and third-party latency pages were collected by a research
pass and are cited as found (**not re-checked line by line**; treat the figures as indicative).

**Agent API shape (AR-10, the call limit).**
- OpenAI function calling: strict mode, enums so invalid states can't be expressed, few tools
  (https://developers.openai.com/api/docs/guides/function-calling). Anthropic tool use: detailed descriptions,
  consolidate related operations into one tool with an action parameter, return high-signal fields only, readable
  names instead of ids (https://platform.claude.com/docs/en/agents-and-tools/tool-use/define-tools,
  https://www.anthropic.com/engineering/writing-tools-for-agents). MCP: `inputSchema`, `structuredContent`, game errors
  in the result (`isError`), not as protocol errors (https://modelcontextprotocol.io/specification/2025-06-18/server/tools).
- Game benchmarks: supplying the legal-move list cuts illegal moves for most models, and retries burn calls
  (Kaggle Game Arena, LLM Chess, SPIN-Bench; BALROG: text beats images).
- **Shape chosen (W2-D-15):** one action (`intent` + `arg`, Byte's single `decision:true` action); `legal_intents` = only
  what is legal now, each with its `arg_kind`, rival ids as readable `rivals[].id`; compact JSON StateView ≤ 8 KB
  (≈ 1–2k tokens); invalid → no retry, AUTO, and the *reason* is in `error` of the response (and in `you.intent`
  next beat); `deadline_s` in the state; an optional `beat` echo so a stale act is refused in words. Facts only.

**Hosting (decision Q4 for Akash).** MagicBlock devnet ER regions from `getRoutes`: `devnet-as` = SGP, `devnet-eu` =
DEU, `devnet-us` = USA (https://docs.magicblock.gg/pages/ephemeral-rollups-ers/api-reference/er/getRoutes.md). Fly.io
does not close idle WebSockets but closes them on deploy (https://docs.fly.io/networking/websockets), 1 GB shared CPU
≈ $7.7/mo in fra (https://docs.fly.io/about/pricing). Railway exempts WebSockets from idle limits
(https://docs.railway.com/networking/public-networking/specs-and-limits), Hobby $5/mo. DigitalOcean 1 vCPU/1 GiB $6/mo
(https://www.digitalocean.com/pricing/droplets). Hetzner cost-optimised plans showed "Unavailable" on 2026-11-25. Free
uptime monitors: UptimeRobot (50 × 5 min), Healthchecks.io (20 checks, dead-man switch for the beat loop). Prometheus
text format needs `Content-Type: text/plain; version=0.0.4` (https://prometheus.io/docs/instrumenting/exposition_formats/).

**LLM latency vs the 10 s deadline / 6 s client timeout (AR-01).** Artificial Analysis medians (2026-11-25, provider
APIs, non-reasoning): Claude Haiku 4.5 TTFT 1.1 s / 92 tok/s, Sonnet 4.5 1.3 s / 56 tok/s, GPT-4.1 1.8 s / 105 tok/s,
GPT-4o mini 1.7 s / 58 tok/s → ≈ 2.5–4 s for 2.5k in / 120 out. **With thinking on**, time to the first answer token
is 9–20 s: most calls would miss 6 s. A gateway leaderboard (Requesty, Oct 2026, mixed workloads) shows p95 totals of
15–31 s: tails are heavy. Current Claude 5.5 models use adaptive thinking (Sonnet 5.5 rejects `thinking: disabled`;
https://platform.claude.com/docs/en/about-claude/models/overview). No key is in this environment, so no round trip
was measured. **Conclusion:** 10 s / 6 s is right for fast models with thinking at low effort and ≤ 150 output tokens
(estimate 2–5 % misses → AUTO); W5 must set low effort, and the gateway never waits past the deadline.

## 8. W2a: the server (2026-11-25)

`src/bin/arena-gateway.rs` (axum 0.8 + tokio), `src/http.rs` (routes), `src/arena.rs` (world + beat driver),
`src/view.rs` (StateView), `src/frames.rs` (frame stream), `src/auth.rs` (redacted secrets, apiKey HMAC, base58).

- **Beat driver** (`arena::drive`): open (`beat` message + SSE `beat_open`, deadline = 10 s) → close when every live
  seat acted or at the deadline → `beat::run_beat` through the chain bridge → frames + events streamed → `verify`
  (or `reload` + a P0 alert line) → snapshot published, long-polls released, SSE `beat_resolved`. A JSON log line per
  live seat per beat (`world, round, beat, seat, intent, source`). Acts arriving while a beat resolves count for the
  next beat if still valid there.
- **Final-only world**: `director::start_final` with three house finalists (W2-D-19).
- **Lid states in frames** come from the program's own scene posing (`world::pose_scene`, Lid Frenzy included);
  `round_facts.final` gives `lit_now`, `open`, and `lighting_next_beat` (lids solid now that the schedule lights or
  opens within one Final beat — a timetable fact, not advice). `your_lid`, `sweeper_next_lids`,
  `ring_retires_in_beats`: W2b.

**Test `server::final_only_house_world_end_to_end`** (real sockets, mock chain, 400 ms deadline): three scripted
house runners over HTTP; a WebSocket spectator from beat 0. One run: **67 beats (55 with intents), 3,886 ticks,
158 house acts, champion slot 2, every beat verified against the chain**. `/replay` re-run from seed + setup + applied
intents reproduces every beat's start tick and hash **and every one of the 3,886 streamed frames, byte for byte**.
Resume from beat `last − 3`: a snapshot, then only that beat onwards. Every StateView returned validates against
`stateview.json` and is ≤ 8 KB. Internal routes: 401 without / with a wrong token, 404 for unknown worlds / seats.
**`server::invalid_intents_get_readable_errors`**: unknown intent, wrong round, missing / self / unknown rival, bad
region, a closed `beat` → HTTP 200 with a readable `error`, view still valid.

Totals at W2a: **23 tests green**, `clippy --all-targets -D warnings` clean.

## 9. W2b: all rounds, restart, Chaos Drops, load (2026-11-25)

- **All 4 rounds, all-agent League through the server** (`server::full_all_agent_league_through_the_server`): 12
  house seats (4 scripted runners, 8 playing AUTO at a 150 ms deadline), **182 beats, every one verified against the
  chain**; one StateView per mode (race, survival, skill, final, ended) validates and carries that mode's facts:
  Race `next_checkpoint`; Survival `goo {height_m, rising_mps, reaches_you_in_s}`, `floor`; Skill `stars[]` (class,
  value, compass region, distance; ≤ 24 nearest), `next_burst_in_s`, `time_left_s`, `carriers`; Final as in §8.
  All are read from rush-core's own functions (`goo_y`, `goo_ticks_to_reach`, `live_stars`, `star_slot`,
  `star_anchor`, `checkpoint`), so they are what the engine will do, not estimates. Not yet: Race `routes` /
  `hazards_ahead`, Survival `gaps_ahead`, Final `your_lid` / `sweeper_next_lids` (schema-optional; W2c+ if time).
- **Deadlines (AR-01):** a beat closes when every live seat acted or at `ARENA_BEAT_DEADLINE_MS` (10 s); missing,
  late or invalid = AUTO (W2-D-01); a late act counts for the next beat if still valid there.
- **Saved state + restart** (`store.rs`, `restart::restart_mid_match_resumes_to_the_same_hashes`): the driver is
  killed after ≥ 60 beats; the log is cut to one beat fewer than the chain ran (a crash after `advance_beat`, before
  the log line) plus a torn half line; a fresh gateway resumes from the state dir against the same chain: the missing
  beat is recovered from the chain's `cur_intents` at its gate, and the finished match equals an uninterrupted run
  **on every beat's hash**, final bytes = the chain's, 0 P0. State files hold no salt key or token (asserted).
- **Chaos Drops in the preview (G-5)** (`chain::chaos_drop_enters_at_the_next_beat_start_on_both_sides`): a Lid
  Frenzy bought while a Final beat is open enters at the next beat's first tick with trigger = start + 1 + 23
  (the program's `ingest_drops` rule, capped at `drop_cut`); preview = chain every beat; the match differs from the
  no-drop match; the replay (intents + per-beat cut + purchases) is byte-exact. The cut and purchases are in the beat
  log and `/replay`. **[CHECK] for W3:** the program-side parity of this rule needs a LiteSVM test on W3's side.

### Load (`scripts/load.sh` under `scripts/heavy-lock.sh`, M2 Air 8 GB, release build, 2026-11-25; raw: `services/arena-gateway/reports/load-2026-11-25.txt`)

Gateway binary unpaced (`ARENA_PACE=0`) with the in-process mock chain; a separate `arena-load` process drives full
all-agent matches (12 seats acting over HTTP) plus S spectator sockets per match from beat 0, and samples the
gateway with `ps`. "Gateway alone" subtracts the preview-only cost measured separately (the mock chain runs the same
`Sim` a second time).

| Matches × spectators | Beats (verified) | Ticks | Gateway CPU | µs/tick (incl. mock) | Preview only µs/tick | Gateway alone µs/tick | Peak RSS | Spectator traffic |
|---|---|---|---|---|---|---|---|---|
| 1 × 10 | 221 (221) | 12,952 | 1.41 s | 109 | 14 | ≈ 95 | 11.6 MB | 61 MB |
| 4 × 10 | 777 (777) | 44,108 | 5.10 s | 116 | 16 | ≈ 100 | 23.3 MB | 209 MB |
| 8 × 25 | 1,471 (1,471) | 82,111 | 17.4 s | 212 | 17 | ≈ 195 | 57.8 MB | 968 MB |

0 alerts in every run. **Cost model:** ≈ 17 µs/tick for the preview + ≈ 7 µs per spectator per tick (frame JSON +
socket writes); ≈ 6 MB of frames per spectator per match (≈ 19 KB/s ≈ 155 kbit/s at real time).
**One small VPS (1 vCPU, 1–2 GB):** at real time (30 ticks/s) a match with 25 spectators costs ≈ 6 ms of CPU per
second (≈ 0.6 % of a core), so CPU allows > 100 such matches; **bandwidth binds first**: 500 concurrent spectators
≈ 9.5 MB/s ≈ 78 Mbit/s. For the hackathon (≤ 3 concurrent matches, the Byte broadcast tab + `/live` viewers) one
small VPS is ample. Reducing frame size (binary / delta frames) is the lever if spectator counts grow.

## 10. W2c: the Byte contract (2026-11-25)

`src/byte.rs`: `/v1/start` (lobby create / join / caster attach / late joiners), `/v1/act`, `/v1/state`, the caster
seat (highlights, focus, sealed predictions, scoring), and the spec generator (`/v1/byte/spec.md`; committed copies
`services/arena-gateway/byte/fall-rush-arena.md` and `…-caster.md`, kept equal to the generator by a test). **Nothing
was uploaded or registered** (rule 5).

**Spec vs Byte's documented shape (proof §6), fixed in the generated spec:** params `string` + `choices`; `finish`
and `result.win` as `{path, equals:[…]}`; `result.score {path, label}`; `state {method, path}` declared; lobby options
`choice`/`bool`; bet `at` arrays, `path` only on `reach`; `watchUrl` uses the saved `{{rid}}`.

**[CHECK] results (doc 05 vs code / Byte):**
| # | Doc says | Result |
|---|---|---|
| C1 | Bet "Makes the Final" `reach rounds_survived at [4]` | ✗ `rounds_survived` = 3 for a finalist (4 = champion): `at: [3]` |
| C2 | Prose "6→5→4→3 agents; the last 3 meet in the Final" | ✗ after D-A1-1: 12 → 8 → 5 → 3 → 1, every seat an agent |
| C3 | Prose "the Final runs on Solana" / "Final's beats are executed by our Solana program" | superseded (doc 17): all four rounds; and the chain sentence appears **only when `ARENA_CHAIN=bridge`** (a mock-chain server says "local test chain") |
| C4 | §3 "≈ 70 decisions per finalist", "≤ 120 calls per player" | ✗ a full match has ≈ 140 decision beats (split-check: 142 / 94 / 149 / 135), and Byte reads state every step (GS §4), so a finalist needs ≈ 280 calls (2 per decision); ≤ 120 is not reachable without holding intents (Q5) |
| C5 | `/v1/state` "not declared in the Byte spec, to keep 1 call per decision" | ✗ GS §4 has Byte read state each step anyway; declared |
| C6 | Caster as a separate entry joins "the same world" | ⚠ two Byte entries are two Byte worlds; the caster cannot pass our world id → attaches to the newest world ([ASK BYTE] 3) |
| C7 | `bool` / `choice` action params | ✗ only for lobby options; actions use `string` |

**Tests (`tests/byte.rs`):** a recorded mock of Byte driven only by our generated spec (substitution per GS §3; the
unset optional `arg` sent as the literal, as `""` and omitted, one agent each): an opener + two joiners via
`{{world}}` + a caster from the caster entry play a full match; all runs finish; 12 seats (3 BYTE + 9 HOUSE);
the caster finishes after the settle. Spec limits (prose ≤ 2,000 chars, ≤ 6 lobby options, ≤ 8 bets, bet ids, `at`
arrays, score label ≤ 12, `watchUrl` only saved variables) and the honest-claims scan (no banned phrase; no on-chain
claim on a mock chain). Re-sent acts (concurrent duplicates) resolve the same beat; a numeric `arg` is refused in
words with HTTP 200; a late joiner gets a finished run with a reason; a body > 2 KB → 413; a bad apiKey → 401.

**Calls per run (unpaced test, mock chain):** knocked-out players **126–184** calls (≈ 58–87 decisions incl.
`watch`), the caster **330**. Before the pacing fixes: 336–380 and 554 (`watch` returned every beat; the caster
spun on refusals). A finalist ≈ 2 × 140 ≈ 280 (estimate from the decision-beat count; not reached by these mock
agents). `ARENA_BYTE_HOLD_BEATS=2`: decisions 39 → 20, calls 88 → 50 on a Final-only run.

**[ASK BYTE] still open, with the mock / switch built meanwhile and the exact question:**
| # | Built meanwhile | Question to send |
|---|---|---|
| 1 | 2D fallback is W6's; nothing in the gateway | "Does WebGL 2 render in the arena capture tab and in the headless renderer? Is there a size or memory limit for the watchUrl page?" |
| 2 | — (W6: keep bottom 200 px and the 420 × 220 px bottom-left clear, per the stream CSS) | "Are the stream overlay positions (bubble 200 px at bottom 20 / left 220, ticker at bottom 150) stable? Any safe zone we should respect?" |
| 3 | `ARENA_BYTE_CASTER=entry`: caster = second game entry, attaches to the newest world | "Can a second game entry (our caster) join a world opened by our player entry, or pass its id? Or should the caster be a role inside one game?" |
| 4 | `ARENA_BYTE_SPECTATE=watch` (10 s long-poll) / `finish_on_out` | "After elimination, is a non-terminal 'spectating' run with a 10 s long-poll action OK, or should the run finish when the player is out?" |
| 5 | house agents are internal seats labelled HOUSE | "Can one account run 5–9 agents concurrently in one world?" |
| 6 | `ARENA_BYTE_MAX_CALLS=400` (warn at 80 %), `ARENA_BYTE_HOLD_BEATS` | "A full match needs ≈ 280 calls for a finalist (≈ 140 decisions, state + act each). Can you raise this game's limit to 800?" |
| 7 | — | "Typical publication review time? Can a match be featured on your channel?" |
| 8 | `ARENA_BYTE_CHAOS_DEFAULT=true` (lobby option) | "Are points bets OK on worlds with crowd chaos (map-wide, announced a beat ahead, never targeted, disclosed in the prose and a lobby option)?" |
| 9 | the unset-param variants all work | "When an optional param is not chosen, do you send the literal '{{arg}}', an empty string, or omit it?" |

## 11. W2d: the bridge job contract (2026-11-25)

`schema/bridge-api.md` v1 (for W4), `src/chain/bridge.rs` (`HttpBridge`, the gateway's client), `src/chain/wire.rs`
(encodings), `src/chain/refbridge.rs` (the contract over the mock chain), `POST /internal/v1/chain-events` (pushed
events → the ticker and the run finish), `ARENA_CHAIN=bridge` in the binary.

- **Idempotency:** every mutating job has an `Idempotency-Key` that is a pure function of the job; the bridge stores
  applied results and replays them; **refusals are not stored** — found by the contract suite: the reference bridge
  first cached a `RevealNotOpen`, so the later legitimate reveal got the stale refusal (rule 3 in bridge-api.md).
- **Retries:** 503 / 429 / 408 / timeouts / connect errors, 6 attempts, 100 ms doubling to 2 s; never a program
  error; 401 never retried. Long-polls for `deadline` and `gate`.

**Tests (`tests/bridge_contract.rs`, runnable by W4 against its bridge with `ARENA_BRIDGE_CONTRACT_URL`):**
| Test | What it proves |
|---|---|
| `contract_program_rules_and_error_mapping` | beat 0 open at create, `core_version` 3, World bytes decode; `WrongBeat {expected}`, `SlotOut`, `RevealNotOpen`, `BadRevealHash` across the wire; a re-sent advance = the first result; a refusal is re-evaluated; the gate World = a fresh preview; `UnknownMatch` |
| `retries_after_a_lost_response_are_idempotent` | commit and advance whose responses are lost after applying: retried with the same key, each job applied once; a resent key returns the first tx; three 503s retried |
| `beats_over_http_with_a_lost_advance_response_stay_verified` | 40 all-agent beats over HTTP with three lost advance responses: every beat verified |
| `full_match_through_the_http_bridge_with_pushed_events` | gateway → `HttpBridge` → reference bridge → mock chain, events pushed back: a Final-only match, 50 beats all verified, no P0, ticker confirmations commit 141 / reveal 141 / advance per beat / settle 1, runs finish on the settle; the events route refuses a missing token (401) and an unknown shape (422) |

Totals: **35 tests green** (two full runs), `clippy --all-targets -D warnings` clean.

## 12. House-agent hooks (W5 interface) — checked against doc 07

| Doc 07 needs | Gateway | Status |
|---|---|---|
| state / act per seat, service token | `/internal/v1/worlds/{id}/seats/{seat}/state\|act` (W2-D-14) | ✅ |
| `say` ≤ 120, `thought` ≤ 160 | clipped, control chars dropped; `thought` shown to spectators the next beat, `say` in `radio` (last 3) | ✅ |
| `intent: "auto"` (timeout, 2 invalid replies, budget "resting") | accepted, logged `source: auto`; send `thought: "resting"` for the label | ✅ |
| SSE `beat_open` / `beat_resolved` / `phase` | `/internal/v1/worlds/{id}/events` | ✅ |
| 6 s timeout → AUTO | runner side; **the gateway never waits past the 10 s deadline**, a missing seat plays AUTO, a late act counts for the next beat only if still valid | ✅ (cannot be blocked by the runner) |
| Personas (5) | `ARENA_HOUSE_PERSONAS` / `house` in the create body; seat ids `house-<persona>[-n]` | ✅ (12 seats: Q2) |
| Scheduler opens League Nights | `POST /internal/v1/worlds` | ✅ |
| Budget / AUTO-rate metrics | `arena_auto_total`, `arena_seat_beats_total` (per persona: W5's own metrics) | partial |

## 13. Fall Rush sync 1 + World polling (2026-11-26)

- **Rebased onto `arena` `3638c6b`** (Fall Rush `d0a7bfe` sync `a003f3b`, docs 17 §8 / 18, prompts): 9 commits,
  no conflicts. `crates/rush-core`, `maps/` and `crates/rush-sim` are unchanged by the sync (`git diff f2b9f68
  3638c6b` empty there), so **no pin moved**: the full suite passed unchanged on the new base (35/35), then 39/39
  with the tests below.
- **The chain World is read by polling, never by subscription (doc 17 §8).** `src/chain/rpc.rs`: with
  `ARENA_ER_RPC_URL` the gateway reads `Arena` + `WorldAcc` from the rollup itself (`getMultipleAccounts`, one
  consistent slot, `processed`, every `ARENA_WORLD_POLL_MS` = 150 ms, one request in flight — `rollup.ts`'s rule);
  gates = `Arena.beat > b ∧ gate_reached`, deadlines = `getSlot ≥ Arena.beat_deadline_slot`. Without an RPC URL it
  polls the bridge's `/world` at the same period. The bridge's `gate` long-poll is no longer used.
  Offsets decoded from program-gated.md v1 §2.1 and checked against W3's `gate.rs` (`ArenaGate` field order) and the
  live `WorldAcc` (`len` 132, `core_version` 142, bytes 208).
- **Tests:** `rpc_layout_round_trip` (encode ↔ decode, the v1 offsets); `the_world_is_polled_every_150_ms` (a gate
  ≈ 1 s away is found after 1.06 s with **8 polls**, none to the bridge's gate long-poll); `full_match_verified_
  from_the_rollup_rpc` (a 72-beat Final-only match, every gate read from a mock rollup JSON-RPC that serves the mock
  chain in the real layout, every beat verified); `no_account_subscription_in_the_gateway` (no `accountSubscribe` /
  `onAccountChange` / `programSubscribe` in `src/`).
- `schema/bridge-api.md` **v1.1**: `world_account` in create / `/world`, §2.1 polling rule for the bridge too, `gate`
  optional.
- **program-gated.md v1.1** (W3: gated `start_final`, `elig_mask` and after-DONE rules, event layouts): **not
  published yet** (checked `arena`, `arena-w3`, the W3 worktree, 2026-11-26). Ready for it: `MatchSpec.final_alive`
  = gated `start_final`; the driver accepts either `elig_mask` / after-DONE behaviour (W2-D-10); account offsets
  live in `rpc::off` (one place to change); events are decoded by W4 and pushed in `schema/bridge-api.md` §4's JSON.

## 14. program-gated.md v1.1 (W3 `998bf93`, 2026-11-27)

W3's requests, all done:
1. **v1.1 is the default** in the preview and the mock chain: `elig_mask` = agent ∧ alive of the gate World,
   refreshed at every gate (and `agent_mask ∧ alive` at the start); a beat ends at `beat_boundary` or at the tick
   the director reaches DONE (`Sim::run_beat` = `run_beat_opts(stop_at_done = true)`). The "accept either" logic for
   the after-DONE rule is removed (v1.1 settles it); the stale-`elig_mask` tolerance stays (free; a v1 chain still
   works). Test: `v1_1_rules_are_the_default_and_a_v1_elig_mask_still_works` — the seed-1 match ends at tick 9,449
   with the pinned DONE hash `8ef9a022db9f26a9`, `advance` afterwards = `MatchOver`.
2. **Events decoded per §8** (`src/chain/events.rs`): `Program data:` lines, `sha256("event:<Name>")[..8]`,
   Borsh payloads of exactly 80 / 69 / 39 / 77 / 40 bytes; wrong sizes and other programs' data refused. The IDL
   (`schema/idl/fall_rush_arena.json`, copied from `docs/arena/interfaces/fall_rush_arena.json` at `998bf93`, sha256
   `006e75bb124c4d5c…`, program `7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`) is checked by `tests/events.rs`:
   all five discriminators equal the IDL's, the field orders and payload sizes equal §8. The bridge may forward raw
   log lines (`kind: ProgramData`) to `/internal/v1/chain-events`.
3. **Pins:** W3 reports W2 pins 2–4 and the mixed pin (9,470 / champion 1) equal on chain and preview = chain at all
   1,833 gates of 13 matches (gateway `f2e2132`). **Pin seed 1 cannot finish on chain yet:** at tick 1,249 one bot's
   route planning (`bots::nav::best_route`, CPU the work meter does not count) needs more than 1.4M CU in one crank
   (`docs/proof/a3/stall-core-request.md`; 2 of 13 League matches). Akash approved a rush-core fix that keeps results
   identical (core owns it). **The gateway changes nothing:** if the fix is result-identical, no pin moves (the
   tests will say so); until then a stalled chain shows up as `await_gate` timing out → `chain_error` alert, the
   world marked `stalled` in `/healthz` (W4 treats "every crank rung out of CU" as a stuck match, v1.1 addendum).

No account offset, instruction argument, error code or event field changed in v1.1, so `chain::rpc::off` and the
bridge wire format stand. Totals: **42 tests green** (two full runs), clippy clean.

## 15. Phase 1 review fixes (G1–G7, C2) and bridge-api v1.2 (critical path, 2026-11-27)

Branch `cp/c-gateway`, rebased onto `arena` `54ea903` (clean: no conflict; `docs/arena/interfaces/program-gated.md`
is identical to `arena`'s). Suite on the rebased base before any change: **42/42**, the same count as before the
rebase (§14). Review register: `docs/arena/reviews/PHASE1-REVIEW.md`; decisions CP-03 / CP-04 / CP-05.

| ID | Fix | Test(s) |
|---|---|---|
| G1 | The preview applies `Arena.cur_intents` read right after the advance (`read_after_advance`, retried while a lagging reader still shows the beat open). The gateway's own rule on its reveal results is an assertion: `BeatReport.intents_assert`, alert `intents_assert`, never a P0. | `g1_a_landed_reveal_with_a_lost_response_is_no_p0` |
| G2 | A failed attempt rolls the preview back (`Sim::snapshot` / `restore`). `resume_beat` reads `Arena.beat` first: if the advance landed (`beat + 1`), no commit / reveal / advance is sent again; preview + verify from the chain's `cur_intents`. A `WrongBeat { expected: beat + 1 }` on any job means the same. The driver retries with resume and stops after `Pacing.max_attempts` (8; alert `beat_stuck`, world `stalled`), never looping forever. | `g2_a_transport_error_after_the_advance_resumes_the_beat`, `g2_a_gate_that_never_comes_stops_the_driver` |
| G3 | `await_gate` (mock, RPC reader, HttpBridge) accepts exactly `Arena.beat == beat + 1`. Further: `ChainError::Ahead` → `Verify::Unverified` (spectators get `verify` with `unverified: true`, not a P0); the next beat resumes and verifies both. More than one beat behind: `BeatError::Behind` → resync from the chain World; the skipped beats are logged with the chain bytes (`reload`), which `restore` loads instead of replaying (P0 records now carry them too: before, a restart after a P0 could not replay its log). | `g3_a_watchdog_advance_is_a_resync_not_a_p0` |
| G4 | `ChainWorld` carries `deadline_slot`, `slot` (RPC `context.slot`), `slot_ms` (Arena offset 1426), `over` (1560). The next beat's local window closes at `min(configured, chain deadline − margin)` (`beat::decision_close`, margin 1.5 s). Mock: a slot clock, the v1.2 P4 extension at the gate (`v11_deadline` fault keeps the old rule), `crank_slots` (a slow gate). | `g4_a_slow_gate_and_the_chain_deadline` (v1.1 rule: ≤ 0.6 s left, the local window closes at once; v1.2: ≥ 9.8 s left) |
| G5 | Core version 3 checked at `GatedStart` (create), at every World read of a beat and on restore, before any preview. Verification compares the raw World bytes (and gate tick, `cur_intents`), not only the FNV-64. | `g5_core_version_is_checked_at_start_beats_and_restore` |
| C2 | Pin: intents set before (program) vs after (gateway) `load_round` give the same World bytes at every tick of the seed-1 all-agent match (9,449 ticks, every map load). | `c2_intents_before_or_after_load_round_give_the_same_world` |
| G6 (CP-04) | A beat's commits are sent concurrently (`join_all`), then its reveals; the bridge coalesces. `CommitClosed`, `RevealNotOpen`, session errors and transport are never beat errors: `RevealNotOpen` reveals are resent after the deadline, the rest play AUTO. `AlreadyCommitted ⇒ ours` removed: the same commitment is a 200, another is `CommitMismatch` → P0, `abort` on chain, the driver stops. | `cp04_seat_job_refusals_wait_for_the_deadline_or_play_auto`, `cp04_a_foreign_commitment_aborts_the_match`, `contract_v1_2_concurrent_seat_jobs_and_commit_mismatch` |
| G7 | `schema/bridge-api.md` **v1.2** (changelog in the file): `abort` job, `Aborted` (consumed: the driver stops, runs finish) and `Settled` built by the bridge, `BeatAdvanced.deadline_slot` (+ optional `GateReached.deadline_slot`), 60xx + 6114 mapping, `CommitMismatch`, `final_alive` → `start_final([u8; 3])` ascending, `GatedStart.seed` = `Match.vrf_seed`, `create.seats`, idempotency tied to the body + in-flight join, no stale "v1" references. | `an_aborted_event_stops_the_driver`, `final_alive_and_create_seats_are_checked`, `contract_v1_2_world_fields_final_alive_and_abort`, `error_mapping_round_trip` |

**Contract suite against an external bridge.** A fault proxy inside the test (between `HttpBridge` and any bridge)
injects lost responses and 503s, so the lost-response tests no longer need the reference bridge; the whole-match
test runs externally when `ARENA_BRIDGE_CONTRACT_GATEWAY` is set and the bridge pushes to it. Run once against D's
bridge (`cp/d-bridge` `116235f`, `node src/main.ts --emulator`, `ARENA_PROGRAM_VERSION=1.2`, a fresh bridge per
test because its pool has 2 arenas and it has no `abort` yet), 2026-11-27:
- `retries_after_a_lost_response_are_idempotent`: **passes**;
- `contract_v1_2_concurrent_seat_jobs_and_commit_mismatch`: fails — a different commitment for a seat returned 200
  (the cached first response) instead of `CommitMismatch` (v1.2 not implemented yet);
- `contract_v1_2_world_fields_final_alive_and_abort`: fails — `/world` has `slot_ms` 0;
- `beats_over_http_…` (P0 at beat 5, tick 452) and `full_match_through_…` (P0 at beat 0): the emulator replays a
  recorded match's Worlds instead of stepping rush-core, so the preview of the reported seed differs — expected for
  that emulator; these tests need a simulating chain (bridge-api v1.2, intro).
These are bridge-side gaps (W4), not gateway failures; the reference bridge passes all 11.

**Totals** on the commit of this section (`CARGO_BUILD_JOBS=2 cargo test --no-fail-fast`, reference bridge, run on
the clean tree): **56 passed, 0 failed**
(bridge_contract 11, byte 5, chain 19, commit 3, events 3, intents 3, restart 1, roster 3, schema 3, secrets 2,
server 3); `cargo clippy --all-targets -- -D warnings` clean.

**Open (gateway):**
- The resync over more than one skipped beat is covered at the beat level (`Behind`) but not by a driver-level test.
- A raw-bytes difference with an equal FNV-64 is not constructed by any test (the stricter compare is in place).
- Claim keys in `create.seats` stay `null` until agent registration carries one (W3c).
- Pin seed 1 on chain still waits on C1 (core).

## 16. Independent review of §15 (2026-11-27): fixes

| ID | Fix | Test(s) |
|---|---|---|
| H1 | A restart between a beat's commits and its advance re-sent AUTO for a seat that had committed another intent → `CommitMismatch` → P0 + abort. Now: the driver writes the beat's validated intents to the store (`<id>.pending.json`, synced) **before** the commits go out; `restore` returns them (`Start.preset`) and the driver re-uses them without a new window. Fallback: `CommitMismatch` carries the ring's commitment (`existing`); the gateway tries every `(code, arg)` under the seat's deterministic salt and, on a hit, reveals that intent. | `h1_a_restart_between_commit_and_advance_resends_the_same_commitments`, `h1_a_commitment_from_before_a_restart_is_recognised` |
| M1 | Giving up (8 attempts, a refused World, a failed resync) aborts the match on chain and ends the run (`phase = ended`, `finished()`, marked done); an `Aborted` that arrives after the driver stopped still ends the run. | `g2_a_gate_that_never_comes_stops_the_driver` (now also: phase, finished, `abort` sent, `over = 2`) |
| M2 | A resync at DONE or a restored DONE World ends with phase `ended` and its champion (set after the beat loop). | `restore_mismatch_is_recorded_and_a_done_world_ends` |
| M3 | A reveal refused `BadRevealHash` / `SessionInvalid` / `Unauthorized` = that seat AUTO (logged), never a beat error. | `m3_a_refused_reveal_plays_auto` |
| M4 | `wire::error_of` matches the name first (bridge-api §4: the name is authoritative). | `error_mapping_round_trip` (`code 6104` + `CommitMismatch` → `CommitMismatch`) |
| M5 | A resync right after an unverified beat raises `p0_suspect` (the chain bytes are recorded with the resync). | — (alert only; not covered by a test) |
| M6 | Gate waits (HttpBridge polling, RPC reader, mock) return `GateOff` when the World shows `over = 2`, even if the push is lost. | `contract_v1_2_world_fields_final_alive_and_abort` |
| LOW | Every beat attempt reads `/world` first (core version before anything is sent; resume); a purchase list shorter than `drop_cut` is re-read; a World with an unknown map is refused (`Sim::from_bytes` / `reload`), impossible `cur_intents` are `BadChainIntents`; a mismatch at the current gate on restore is counted and recorded (the last record is amended with the chain World; `load_open` applies the amendment); G5 on the create-timeout path; 401 / 403 = `BridgeAuth` (alert, stop, no retries); beat 0's window from the chain deadline set at `start_sim`. | `untrusted_chain_data_is_validated`, `restore_mismatch_is_recorded_and_a_done_world_ends`, `a_wrong_token_fails_loudly`, `g5_…` (now: no commit / reveal / advance sent before the check) |
| Contract | `final_alive` malformed (2 / 4 slots, a slot ≥ 12, outside `agent_mask`) and the `create.seats` rules are `GateBadArg` before any transaction, tested in `bridge_contract.rs` (the mock models the program's own `InvalidChampion` / `SlotNotAlive`: `the_program_refuses_a_final_without_three_slots`); the abort test checks the `Aborted` push; `contract_program_rules_and_error_mapping` checks the preview byte for byte from the seed the bridge reported (so also against an external bridge). | as named |
| Tests that could not fail | `g2_a_transport_error_…` asserts no commit / reveal / advance is sent again (mock call counters); `g4_the_driver_closes_the_window_at_the_chain_deadline` (driver level: a 30 s local window, a chain that leaves none, RUSH beats resolve at once); `an_aborted_event_stops_the_driver` pushes only the event (no chain state change), so only the listener can stop it. | as named |

`docs/arena/interfaces/program-gated.md` on this branch = `arena-cp` `dbc7c13`'s v1.2 draft (no gateway-side edit).

## Requests for W1 / W3 / W4

| To | Request | Why | Gateway meanwhile |
|---|---|---|---|
| W3 | ~~A gated `start_final` branch~~ **done in v1.1** (`start_final(slots: [u8; 3])`) | (Final-only matches in gated mode; same rule as the live `start_final`: listed slots alive, the rest eliminated in round 3) | `rounds: final_only` (doc 05 lobby option, the short demo) | Preview + mock implement it (W2-D-19); **needs Akash's OK to send (Q3)** |
| W3 | ~~Pick one behaviour for notes 1–2~~ **done in v1.1** | — | v1.1 default (§14) |
| W3 | Throughput note: with D-A1-1 every seat is an agent, so 12 commits + 12 reveals per RUSH beat (doc 17 §6 assumed 6). ≈ 140 RUSH beats × 25 tx ≈ 3.5k tx + cranks per match | budget re-check against ~108 tx/s per sender | — |
| W4 | Implement `services/arena-gateway/schema/bridge-api.md` **v1.2** (§7 checklist) and pass `tests/bridge_contract.rs` against your bridge (`ARENA_BRIDGE_CONTRACT_URL`) | the gateway's chain boundary | reference bridge + mock |
| W4 | Push `BeatAdvanced.drop_cut` and the DropQueue purchases (`World.drops`) | G-5 preview | mock |
