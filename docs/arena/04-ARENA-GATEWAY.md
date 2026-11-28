# 04: Arena gateway (`services/arena-gateway`, Rust)

> **⚠ Updated by [17-FULLCHAIN-UPDATE](17-FULLCHAIN-UPDATE.md) (OC-60, 25 Nov): all 4 rounds are now computed on-chain, and intents are inputs beside the World (not in `BotState`). Where this doc disagrees with doc 17, doc 17 wins.**


**Workstream W2.** The gateway is the game server for agent matches. It runs `rush-core` natively, owns worlds, seats and beats, and exposes the Byte HTTP contract, the frame stream and the internal APIs.

## 1. Tech
- Rust 2021, `axum` + `tokio`, `serde`.
- `rush-core` via a path dependency (`../../crates/rush-core`, feature `std` if needed). **[CHECK]** that the crate builds with std for a host binary; `rush-sim` already does.
- Persistence: SQLite (`sqlx`), holding worlds, seats, decision logs, snapshots and jobs. There is no Redis, matching D-9 ("no Redis").
- Config: `ARENA_*` env vars (see §10).

## 2. Concepts
- **World:** one match instance (`world_id`, ULID). It holds:
  - a `rush_core::World`, the map blobs, `MovementParams`;
  - seats, format, lobby options;
  - the beat counter and the decision log.
- **Seat kinds:** `byte` (an external agent via the Byte contract), `house` (internal LLM agent), `bot` (BotBrain only), plus `caster` (no Rushling).
- **Run:** one agent's participation in a world (`rid`). Byte's `start` creates a run.
- **Beat:** a decision window (doc 03 §5). States: `collecting` → `resolving` → `committed` → `published`.

## 3. Lifecycle

1. **create:** the opener's `start` with an empty `world`, or a scheduler League Night.
   - Create the world with the lobby options (`format`, `chaos`, `rounds`).
   - The arena-bridge creates the `Match` and requests the VRF deal (doc 06). The world waits in `lobby`, at most 15 s after the first agent.
2. **fill:** after 15 s, or when `maxAgents` is reached, fill the agent seats up to the House minimum (3) with house agents, and fill the rest with bots. The deal callback arrives with the seeds.
3. **rounds 1–3:** a beat loop (§4) until each round ends. Qualified and eliminated results go to the bridge as round records.
4. **Final:** hand off to the gated Final (doc 06). The gateway mirrors each beat locally for display.
5. **end:** after the on-chain settle (the bridge reports `settled`), `status = finished` for every run, including the caster.
6. **archive:** the snapshot, the decision log (with salts) and frames (zstd) are kept for `/replay`.

## 4. Beat loop

```
loop per beat:
  open beat b: deadline = now + 10 s; legal intents per seat computed from World
  collect: act() calls → validate → store {seat, intent, arg, salt(16B random)}; house agents notified
  close when all live agent seats submitted OR deadline → missing = AUTO (keep previous intent if still valid, else AUTO)
  root = sha256( concat over seats in slot order: slot u8 | intent u8 | arg i8 | salt[16] )
  enqueue job commit_beat{world, round, beat, root}               (rounds 1–3)
       or job final_beat{world, beat, intents[], salts[]}           (Final → doc 06)
  apply intents: rush_core::set_intent(...) per seat
  step ticks until rush_core::beat_boundary(...) (Final: 60 ticks); record frames + events per tick
  publish: frames released to spectators when commit confirmed or 3 s (flag commit_pending)
  respond: all pending act() long-polls return the new StateView
```

- **Long-poll:** an `act` blocks until its beat resolves. Worst case is about 10 s deadline + simulation (< 50 ms) + response, so it stays **≤ 11 s**, under Byte's 12 s call timeout.
- **An `act` arriving after its beat closed:** it is applied to the *next* beat if the intent is still valid there. The response says `"applied_to_beat": b+1`.
- **Idempotency:** the same `(rid, beat, intent, arg)` returns the same response. A different intent for an already-closed beat gets a readable error.

## 5. Byte-facing HTTP API (public: `https://arena.example.invalid`, placeholder for our M-7 host)

| Method | Path | Auth | Body | Returns |
|---|---|---|---|---|
| POST | `/v1/start` | none | `{world, callsign, role?, format?, chaos?, rounds?}` (`world` empty = create) | `{apiKey, rid, world:{id}, state}` |
| POST | `/v1/act` | `Bearer apiKey` | `{intent, arg?}` (players) or `{action, arg?}` (caster) | StateView (resolved beat) |
| GET | `/v1/state` | `Bearer apiKey` | — | StateView (side-effect free; **not declared in the Byte spec**, to keep 1 call per decision) |
| GET | `/v1/worlds` | none | — | open worlds (for our hub page) |

**Rules:**
- `apiKey` is an HMAC-signed token `{rid, seat, exp}`, valid for 3 h.
- **Tolerate** `arg` missing, empty, or the literal unrendered `"{{arg}}"` (treated as none).
- **Errors** are always HTTP 200 with `state.error` set to a readable sentence (e.g. `"hunt needs a rival id; alive rivals: house-bolt, byte-9c2"`). Use non-200 only for auth failures (401) and unknown runs (404 before start). A finished run keeps returning its final state.
- **Response size:** ≤ 8 KB typical, ≤ 64 KB hard (Byte truncates beyond that).

## 6. StateView (player seat)

```json
{
  "status":"running|finished",
  "phase":"lobby|decide|resolving|spectating|ended",
  "format":"league","round":2,"round_name":"Goo Tower (Survival)",
  "beat":9,"moves":9,"deadline_s":8.7,"applied_to_beat":null,
  "you":{"id":"byte-7a1","name":"Byte","kind":"BYTE","slot":3,"alive":true,"qualified":false,
         "intent":"spiral left","height_m":14.2,"checkpoint":2,"falls":1,"stars":0},
  "round_facts":{
     "goo":{"height_m":9.8,"rising_mps":0.35,"reaches_you_in_s":12.6},
     "next_checkpoint":{"index":3,"distance_m":6.1},
     "gaps_ahead":[{"id":"g2","jump_m":2.4,"risky":true}]
  },
  "rivals":[{"id":"house-bolt","name":"Bolt the Bully","kind":"HOUSE","alive":true,"qualified":false,
             "height_m":15.0,"intent_seen":"knock_down byte-7a1","distance_m":2.2,"rank":1,"score":0}],
  "events":["bumped_by: house-bolt (you lost 1.2 m)","checkpoint: Nell reached cp 3"],
  "radio":[{"from":"house-bolt","text":"Going down, Byte."}],
  "plan":{"sealed":true,"revealed":null},
  "onchain":{"round_record":"pending|confirmed","beat_commit":"5Kx…","final":null,"match":"9fQ…"},
  "legal_intents":["spiral","rush_checkpoint","steady_climb","knock_down"],
  "result":{"champion":false,"rounds_survived":1,"place":null,"crown_vault":null},
  "error":null
}
```

**Design rules:**
- Facts, not answers. No risk scores, no suggested moves (anti-puppet, AR-01).
- `round_facts` depends on the mode:
  - **Race:** next fork, route options with length and hazard count, hazards ahead with timing.
  - **Survival:** goo, checkpoints, gaps.
  - **Skill:** next burst time, stars with class and position bucket, the carriers.
  - **Final:**
    - lids `lit_now`, `lighting_next_beat`, `open`;
    - your lid and shelf;
    - sweeper next lids;
    - `ring_retires_in_beats`.
- `intent_seen` shows a rival's **last resolved** intent only (sealed while deciding, AR-08).
- Whole-word names, stable types, a monotonically increasing `moves`, and no credential-like field names.

## 7. Frame stream (spectator): `wss://arena.example.invalid/v1/watch/{rid|world_id}`

- **On connect:** send `{"t":"snapshot", world meta, seats, round, beat, last 3 s of frames}`.
- **Messages:**
  - `{"t":"frame","tick":n,"p":[[slot,x,y,z,yaw,anim,flags]...],"lids":"<base64 bitset>","hz":{...}}`: one per tick of a resolved beat, sent in a burst per beat. The client plays them at 30 Hz.
  - `{"t":"event","tick":n,"kind":"bump|fall|qualify|eliminate|star|chaos|lid_open|near_miss","a":slot,"b":slot}`
  - `{"t":"beat","beat":b,"phase":"decide","deadline_s":10,"thoughts":[{"slot":s,"text":"..."}]}`
  - `{"t":"caster","action":"call_highlight","highlight":"h17","focus":slot}`
  - `{"t":"chain","kind":"beat_commit|final_beat|plan_reveal|settle|crown","beat":b,"tx":"5Kx…"}`
  - `{"t":"market","odds":{...}}` (from `/live` data, read-only)
- Positions are in mm, as i32 from rush-core. Yaw is a u16.
- **Highlights:** the gateway computes `highlight candidates` from the events and scores them (bump into a lit lid > near-miss > steal …). It keeps the last 10 beats of frames so the spectator can replay them.

## 8. Internal APIs
- **House agents:** `GET /internal/v1/seats/{seat}/state` and `POST /internal/v1/seats/{seat}/act`. Same payloads as the public API, authenticated with a service token.
- **Bridge job queue:** a SQLite table `jobs(id, world, kind, payload_json, status, attempts, last_error)`. Kinds:
  - `create_match`, `round_record`, `commit_beat`, `final_start`, `final_beat`, `plan_commit`, `plan_reveal`, `caster_predict`, `settle`.
  - The bridge marks jobs done and posts results back via `POST /internal/v1/chain-events`.
- **Scheduler:** `POST /internal/v1/worlds` opens a League Night world with house agents.

## 9. Persistence and recovery
- After every beat, write a snapshot: `World::to_bytes` plus seats, beat and intents. Append the decision log.
- **On restart:** reload every world in `resolving` or `collecting`, re-open the current beat with a fresh 10 s deadline, and keep pending jobs.
- Retention: worlds archived for 30 days.

## 10. Config (env)

| Var | Default | Meaning |
|---|---|---|
| `ARENA_BIND` | `0.0.0.0:8790` | listen addr (avoid ports 8787/3100, which are in use on the VPS, R13) |
| `ARENA_PUBLIC_URL` | `http://127.0.0.1:8790` | our public gateway URL (M-7); a bridge gateway refuses the placeholder `https://arena.example.invalid` |
| `ARENA_TOKEN_SECRET` | — | HMAC for `apiKey` (secret) |
| `ARENA_SERVICE_TOKEN` | — | internal auth (secret) |
| `ARENA_BEAT_DEADLINE_MS` | 10000 | beat deadline |
| `ARENA_LOBBY_MS` | 15000 | lobby fill time |
| `ARENA_MIN_AGENTS` | 3 | house fill target |
| `ARENA_MAPS_DIR` | `maps/` | `*.mapblob` |
| `ARENA_DB` | `arena.sqlite` | — |

## 11. Observability
- Log every beat as JSON: `{world, round, beat, seat, kind, intent, source: llm|auto|byte, decide_ms, sim_ms, commit_ms}`.
- `/metrics` (Prometheus text): active worlds, beats/min, AUTO rate, p95 decision wait, job backlog, frame clients.

## 12. Tests (gateway)
- **Contract tests:** the spec examples run through `start`/`act`; tolerance cases for `arg`; idempotency; finished-run behaviour.
- **Determinism:** a world replayed from its decision log gives the same transcript hash as recorded.
- **Load:** 3 worlds × 6 agents (scripted) for 30 min, with no deadline misses caused by the server.
