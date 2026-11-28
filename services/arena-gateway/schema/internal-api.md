# Gateway APIs v1 (frozen W2-0)

Payload schemas: `stateview.json` (player and caster views), `frames.md` (spectator stream). This file freezes the
routes, auth, timing and the gateway ↔ chain boundary. Byte-facing details follow doc 04 §5 / doc 05 §2.

## 1. Public (Byte contract, `https://arena.example.invalid`) — v1.1 (W2c)

| Method | Path | Auth | Body | Returns |
|---|---|---|---|---|
| POST | `/v1/start` | none | `{world, callsign, role?, format?, chaos?, rounds?}` (`world` empty or unrendered = create a lobby) | `{apiKey, rid, world:{id}, state}` |
| POST | `/v1/act` | `Bearer apiKey` | players `{intent, arg?}` (`intent: "watch"` while spectating); caster `{action, arg?}` | StateView |
| GET | `/v1/state` | `Bearer apiKey` | — | StateView (side-effect free; **declared** in the Byte spec: Byte reads state every step, GS §4) |
| GET | `/v1/byte/spec.md?role=player\|caster` | none | — | the spec document we upload (generated; committed copies in `byte/`) |
| GET | `/v1/worlds` | none | — | `[{id, format, rounds, phase, beat, seats, max_agents}]` |
| GET | `/v1/watch/{world_id}` | none | WebSocket upgrade | `frames.md` |
| GET | `/replay/{world_id}` | none | — | §3 |

- Errors are HTTP 200 with `error` (a sentence); non-200 only for 401 (missing / bad / expired apiKey), 404 (a
  valid key for a world this gateway no longer has), 413 (body > 2 KB), 400/422 (malformed JSON). A finished run
  keeps answering.
- `arg` may be missing, `""`, the literal `"{{arg}}"`, or a number / bool (Byte keeps a whole-string placeholder's
  type, GS §3); words only (rival ids, region / route / side / shelf / star), never slot numbers.
- **Lobby:** the first `start` with an empty `world` opens a lobby (options `format`, `chaos`, `rounds`); joiners
  pass `{{world}}`; the lobby closes `ARENA_LOBBY_MS` after the first agent or at 12 agents; empty seats are filled
  by `ARENA_SEAT_FILL` (house agents). A `start` for a running or full world returns a **finished** run with a
  readable reason (Byte's `finish` matches; no hanging run).
- **Pacing per call (Byte's 400-call budget):** a player's `act` returns when the seat's **next decision** opens (or
  it is out / the match ended), at most 11 s; a refused intent returns at once (the agent may correct it); `watch`
  waits 10 s (or until the match ends); a caster's `act` returns at the next beat with decisions, refusals included.
- **Hold (`ARENA_BYTE_HOLD_BEATS`, default 1):** a Byte agent's intent is re-committed for that many decision beats
  while still valid (Q5).
- **Caster:** `start` with `role: caster` (the caster's own Byte game entry sends it). It attaches to the `world` it
  names, else to the newest lobby / running world (a separate Byte entry cannot pass our world id; [ASK BYTE] 3).
  Actions `call_highlight <highlights[].id>`, `focus <agent id>`, `predict_winner <agent id>`,
  `predict_next_out <agent id>`, `pass`. Predictions are shown only as `{kind, sealed: true}` until they resolve.
  Scoring: a correct winner call 10 + max(0, 40 − beat / 4); a correct next-out call 10. The run finishes when the
  match is settled on chain (or 120 s after DONE without a settle).
- `apiKey` = `<rid>.<world>.<exp>.<hmac>` (3 h), signed with `ARENA_TOKEN_SECRET`; the rid encodes the seat
  (`r-<hex>-s<slot>`, `r-<hex>-c` caster), so runs survive a gateway restart without stored secrets.
- Rate limits (doc 12 §2): **not yet** — a W2d+ item (Byte calls are bounded by its own budget; `/v1/start` and
  `/v1/watch` per-IP limits are the gap).

## 2. Internal (house agents, doc 07 §3) — `Authorization: Bearer $ARENA_SERVICE_TOKEN`

**v1.1 (W2a):** seat routes are scoped by world (W2-D-14). Seat ids (`house-bolt`, …) repeat across worlds, so the
doc 07 path `/internal/v1/seats/{seat}/…` was ambiguous. W5 has not started; this is its interface.

| Method | Path | Body | Returns |
|---|---|---|---|
| POST | `/internal/v1/worlds` | `{format?, rounds?: full\|final_only, house?: [persona ids], seed?: hex32 (mock chain only)}` | `{id, seats[]}` (scheduler: League Night); errors as `{error}` |
| GET | `/internal/v1/worlds/{id}/seats/{seat}/state` | — | StateView |
| POST | `/internal/v1/worlds/{id}/seats/{seat}/act` | `{intent, arg?, say?, thought?, beat?}` (`say` ≤ 120, `thought` ≤ 160 chars, control chars dropped) | StateView after that beat resolved (long-poll ≤ 11 s) |
| GET | `/internal/v1/worlds/{id}/events` | — | SSE: `beat_open {beat, deadline_s, seats[]}`, `beat_resolved {beat}`, `phase {phase, round}` |
| POST | `/internal/v1/worlds/{id}/caster/act` | `{action, arg?, line?}` | the HOUSE CASTER (W5 R-3/4/5): caster view + `label: "HOUSE CASTER"`, `byte_caster_active`; returns at the next decision beat |
| GET | `/internal/v1/worlds/{id}/caster/state` | — | the house caster's view (side-effect free) |
| POST | `/internal/v1/chain-events` | `ChainEvent` JSON (§4) | `{ok}` — bridge → gateway, `Bearer $ARENA_BRIDGE_TOKEN` (W2d) |

- 401 without / with a wrong service token; 404 for an unknown world or a seat that is not a house seat.
- **SSE resume (W5 R-2):** every event carries an SSE `id` (per world, +1 each event). A client that reconnects with
  `Last-Event-ID: <id>` (or `?from=<id>`) first receives the events after it that are still in the ring (the last 256),
  then the live stream, without duplicates. `phase {phase: "round", round, beat}` is sent when a round's first beat
  opens (besides `ended` / `aborted`).
- **House caster (W5 R-3/4/5):** the same actions as the public caster role, scored as `house-caster`; its frames
  carry `by: "HOUSE"` (Byte casters' `by: "BYTE"`). It **yields** while a Byte caster acted or read state in the last
  60 s: the act is refused with a readable `error` and nothing is published. `line` (≤ 140 chars, control characters
  dropped; the runner moderates it) is published as `{"t":"caster","action":"line","of":<action>,"line","by"}` after
  an accepted action; the public `/v1/act` takes the same optional `line` for Byte casters.
- `intent: "auto"` is accepted and logged `source: auto`. `beat` (optional): naming a beat that already closed gets a
  readable refusal (`"beat 3 already closed; now deciding beat 5"`); without it an act applies to the open beat, or
  to the next one if the beat is resolving (`applied_to_beat`).
- **House runners cannot block the gateway (W5 hook):** the beat closes at the deadline whatever the runner does; an
  act that arrives late counts for the next beat only if still valid there; a runner that never answers plays AUTO.
  The 6 s LLM timeout and the budget caps live in the runner.

Also public (no auth): `GET /healthz` (`{ok, worlds, stalled[], chain}`), `GET /metrics` (Prometheus text,
`text/plain; version=0.0.4`: `arena_worlds_active`, `arena_beats_total`, `arena_seat_beats_total`, `arena_auto_total`,
`arena_p0_total`, `arena_frame_clients`).

## 3. Replay (`/replay`)

A match is fully determined by its seed, setup and the intents applied per beat (program-gated.md §6):
```json
{"v":1,"core_version":3,"world":"w-…","seed":"<hex32>",
 "setup":{"agent_mask":4095,"final_alive":null,"recipe":"program-gated-v1.1 §6.1"},"seats":[…],"finished":true,
 "beats":[{"beat":0,"start_tick":0,"ticks":120,"intents":"<hex 24 bytes: 12 × [code, arg]>","hash":"<u64 hex at the gate>",
           "live_mask":0,"verified":true}]}
```
Replaying = `Sim::new_match(seed, agent_mask, final_alive)`, then per beat: set `intents`, run to `beat_boundary`; every `hash`
must match (`ticks` and `start_tick` are checks, not inputs: the program ends beats itself, G-1). Salts are **not** in
the replay; they are public in the reveal transactions after the reveal and the replay does not need them.

## 4. Gateway ↔ chain (`ChainBridge`, `src/chain/mod.rs`)

Frozen by W3: `docs/arena/interfaces/program-gated.md` **v1** (commitment §3, instructions §4, lifecycle §5,
determinism §6, errors §7, events §8). The trait mirrors it:

```rust
async fn create_match(&self, spec: &MatchSpec) -> ChainResult<MatchKeys>;   // {arena, match_} PDAs; beat 0 open
async fn commit(&self, m: &MatchKeys, beat: u32, slot: u8, commitment: [u8; 32]) -> ChainResult<TxRef>;
async fn reveal(&self, m: &MatchKeys, beat: u32, slot: u8, code: u8, arg: i8, salt: [u8; 16]) -> ChainResult<TxRef>;
async fn advance(&self, m: &MatchKeys, beat: u32) -> ChainResult<TxRef>;      // advance_beat(beat), no ticks (G-1)
async fn await_deadline(&self, m: &MatchKeys, beat: u32) -> ChainResult<()>;   // window closed → missing = AUTO
async fn await_gate(&self, m: &MatchKeys, beat: u32) -> ChainResult<ChainWorld>; // GateReached of `beat`
async fn read_world(&self, m: &MatchKeys) -> ChainResult<ChainWorld>;
fn subscribe(&self) -> broadcast::Receiver<ChainEvent>;  // GatedStart, IntentCommitted, IntentRevealed, BeatAdvanced, GateReached, Settled
```
`ChainWorld` = `{core_version, beat (open), gate_reached, gate_tick, bytes, cur_intents, live_mask, auto_mask,
elig_mask}`; `ChainError` = `ArenaError` 6100–6113 + `Transport`.

**Per beat** (`src/beat.rs`): validate on the gate World (missing / invalid = AUTO) → `commit` for every seat in the
chain's `elig_mask` → `reveal` each → `advance` (on `DecisionOpen`: `await_deadline`, then `advance`) → preview with
the program's rule (`Sim::gate`: live = agent ∧ alive ∧ simulates in RUSH; revealed ∧ `intent_valid` else AUTO) →
`await_gate` → refuse `core_version ≠ 3`; compare `cur_intents`, gate tick, `World::hash()`. Any difference = P0: the
chain wins, the preview reloads from the chain bytes and intents.

**Salts** (W2-D-04): `HMAC-SHA256(ARENA_SALT_KEY, "fallrush-arena-salt-v1" ‖ arena ‖ match ‖ slot ‖ beat LE)[..16]`,
a keyed PRF (HMAC-DRBG-style), unpredictable without the key; nothing secret is stored before the reveal.

Implementations: `MockChain` (in-process, enforces §4's rules; now) and an HTTP/queue client for the W4 bridge (W2d).

### Notes for W3 / W4 — resolved by program-gated.md v1.1 (2026-11-26)
1. `elig_mask` = agent ∧ alive of the gate World, refreshed at every gate (v1.1). The gateway and its mock do this;
   a v1 chain's one-beat-stale mask is still tolerated (a commit refused `SlotOut` skips that seat).
2. A beat ends at `beat_boundary` **or** at the tick the director reaches DONE (v1.1). `Sim::run_beat` does this by
   default; the match's final World is the World at DONE (= `rush-sim split-check`'s). After DONE, `advance` fails
   `MatchOver` and the bridge calls `end_sim`.
3. `set_league` (D-A1-1) landed in `f2b9f68`; pins re-taken (proof §5); W3 found pins 2–4 and the mixed pin equal on
   chain (A3 §8).
