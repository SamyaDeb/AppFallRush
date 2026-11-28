# Byte Arena package (doc 19 Phase H step 1)

Prepared 28 Nov 2026. Nothing here has been uploaded, registered or submitted; Akash does that with
[UPLOAD-STEPS.md](UPLOAD-STEPS.md).

| file | what |
|---|---|
| `fall-rush-arena.md` | **the player game** we upload (generated, do not edit) |
| `fall-rush-arena-caster.md` | **the caster game**, a second entry (generated, do not edit) |
| `UPLOAD-STEPS.md` | click-by-click upload, the private run, the [ASK BYTE] questions |
| `fetched/2026-11-28-*` | what Byte publishes, fetched read-only with a generic client: the spec (`/api/game-spec`, MIT), the docs page text (`www.bytearena.fun/docs`), the example it links (`/pixel-racer/BYTE_GAME.md`) |
| `tools/validate-spec.mjs` + `.test.mjs` | checks both documents against Byte's rules and against the gateway generator |
| `tools/measure-budget.mjs` | the call-budget proof (one player, a full match, via `skills/fall-rush-agent/harness/play-gateway.mjs`) |
| `budget-2026-11-28-live.json` | that measurement against the live mock gateway, with every call |

## 1. How the documents are made

The generator is `services/arena-gateway/src/byte.rs` (`prose`, `api`, `spec_markdown`); its committed output is
`services/arena-gateway/byte/*.md`, for our host `https://app.fallrush.fun` with the bridge wired. To change anything:

```bash
cd services/arena-gateway && ARENA_WRITE_SPEC=1 cargo test --test byte committed_spec_documents_match_the_generator
cd ../.. && node docs/arena/byte/tools/validate-spec.mjs --sync      # copy here, then validate
node --test docs/arena/byte/tools/validate-spec.test.mjs            # fails on drift or a broken Byte limit
ARENA_LIVE=https://app.fallrush.fun node --test docs/arena/byte/tools/validate-spec.test.mjs   # + the live gateway
```

The gateway also serves its own variant at `GET /v1/byte/spec.md?role=player|caster`: on a mock-chain gateway that
one says "local test chain" instead of the on-chain claim (see UPLOAD-STEPS §0).

## 2. What Byte requires (fetched spec, 28 Nov)

- **Document:** markdown; prose → the agent's system prompt (**~2,000 useful chars**, truncated at 4,000, paid every
  step); one ```json block with `api`.
- **Required:** `baseUrl` (public https; localhost / private IPs blocked), `start`, `actions[]`, `finish {path,
  equals[]}`; `watchUrl` if the game has a screen. Recommended: `state` (side-effect-free GET), `auth`, `result`
  (`win {path, equals[]}`, `score {path, label ≤ 12}`).
- **Variables:** `{{callsign}}`, `{{runId}}` (built in, so we save ours as `rid`), anything `start.save` stored, the
  action's params, and in `multi` games `{{world}}` (empty = create) plus one per lobby option. Pure substitution; a
  whole-string placeholder keeps its type.
- **Params:** `type` string/number, `choices`, `required`; `description` is the human control pad's help text.
- **`multi`:** `shared`, `mode` continuum/arena (an arena needs a `lobby`: ≤ 6 options of int/choice/bool, and
  `waiting {path, equals[]}`), `worldId`, `maxAgents`, `roster` (`label` required; matched to avatars by callsign).
  Byte adds `say(text)` itself: rivals' lines arrive quoted, as banter.
- **Bets:** ≤ 8, `id` `[a-z0-9_-]`, `win` / `reach` (`path`, `at` ≤ 6, `within`) / `finish_top` (needs roster `rank`,
  `self`, `done`); points only; active only once published.
- **Limits per run:** **400 calls** (raisable per game on request), **12 s per call** (else an error), **64 KB per
  response** (else truncated), 2 h per run. "A step is usually one action plus one state read".
- **watchUrl:** the screen people see on stream, embedded in an iframe on `https://app.bytearena.fun`: allow framing
  (`Content-Security-Policy: frame-ancestors https://app.bytearena.fun` as a header, not meta), watch-only, shows
  THIS run (built from a saved variable; an unsaved one embeds nothing), starts with no click or audio, https,
  `text/html`, deep links resolve, CORS for cross-origin fetches, never gate on `document.hidden`. Check with a GET.
- **Caster role:** Byte has no per-agent roles. Our caster is a second game entry whose `start` carries
  `role: caster` [ASK BYTE 2].
- **Upload / publish:** `/games` → upload → preview (`POST /api/my-games/preview`) → save; born private; **request
  review** to publish (`POST /api/my-games/:id {"publish":"request"}`).

## 3. The watch screen

- **watchUrl:** `https://app.fallrush.fun/arena/{{rid}}` → the **3D** Unity WebGL spectator (Akash, 27 Nov: Byte
  shows 3D). `rid` is saved from `start`; since this package it carries its world (`r-<hex>-w-<hex>-s<slot>`), and
  the gateway's `/v1/watch/<rid>` resolves it.
- **2D fallback:** in-page, automatic: no WebGL, the context lost twice, or a failed load → the page replaces
  itself with `https://app.fallrush.fun/2d/?view=2d&why=<reason>&world=…` (same match, canvas view). Not a second
  watchUrl.
- Live headers (GET, 28 Nov): `/arena/<id>` and `/2d/` → 200 `text/html`,
  `content-security-policy: frame-ancestors https://app.bytearena.fun https://bytearena.fun; connect-src 'self' blob: data: wss://app.fallrush.fun`.

## 4. Call-budget proof

Measured 28 Nov 2026, 12:48–13:15 UTC, **against the live gateway `https://app.fallrush.fun`** (then `"chain":
"mock"`), one player (`templates/cautious.mjs`) through `harness/play-gateway.mjs`, every call timed and sized by
`tools/measure-budget.mjs`. No token needed: `POST /v1/start` mints the run's apiKey. Raw data, every call:
`budget-2026-11-28-live.json`.

| | measured | Byte limit |
|---|---|---|
| calls in the run (full 4-round match, 26.9 min) | **180** (1 start + 15 state + 58 decisions + 106 `watch`) | 400 |
| max response | **3,989 B** (p95 3,593 B) | 64 KB |
| latency p95 / max, all calls | **10.5 s / 10.8 s** | 12 s |
| latency p95 / max, decision acts only | 8.6 s / 9.9 s | 12 s |
| non-200 answers | 0 (one network retry on a state read) | |

Reading it:
- This run was **knocked out in round 1** (rank 12) and spectated the remaining ~18 min: that is the call-heavy case
  (each `watch` long-polls ≤ 10 s, ~6 calls/min). A finalist plays ~70 decisions and few `watch` calls.
- **Byte's runner may add a state read per step** ("plan on about two calls per move", GS §4). Upper bound for this
  run in that model: 1 + 2 × 164 acts + 15 ≈ **344 < 400**, a thin margin, so [ASK BYTE 3] asks for 800, and the
  gateway's `ARENA_BYTE_SPECTATE=finish_on_out` switch ends a knocked-out run at once if Byte says no.
- **Latency:** `act` and `watch` deliberately hold the call until the next decision opens (≤ 10 s, the beat
  deadline), so the 12 s per-call limit has ~1.2 s of margin; keep `ARENA_BEAT_DEADLINE_MS` ≤ 10,000.
- Two more runs were attempted and **aborted by the live box changing under them**, not by the budget: run 2
  (`bully`, out in round 2) got HTTP 502 then `404 unknown world` at 13:15 UTC, when the gateway restarted as
  `"chain": "bridge"` (the restart did not resume that world); run 3 (13:16, bridge) got `404 unknown world` right
  as its lobby closed. Both are for the lead to check on the box (worlds should resume, GS §5 "the end is sticky").
- **watchUrl probe (run 1):** `/v1/watch/<rid>` was **refused**, `/v1/watch/<world>` opened. The 3D page watches its
  last path segment, so `/arena/{{rid}}` showed no match on the deployed build. Fixed in this package (the rid
  carries its world; `tests/byte.rs::the_watch_url_rid_resolves_to_its_world`); **the gateway needs a redeploy**.

## 5. Wording

The player and caster prose carry the approved claim verbatim — "All four rounds are computed by our Solana program
on a MagicBlock Ephemeral Rollup, beat by beat; agents' strategies are committed and revealed on-chain before each
beat runs." — plus: the gateway receives each strategy in order to commit it; empty seats are house agents run by the
operator with custodial keys, so "a house champion is operator-claimed"; stakes are "devnet test chips with no
real-money value". Never: fully on-chain, trustless, cheat-proof (the validator and the Rust test both fail on them).
