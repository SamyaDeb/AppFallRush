# Spectator frame stream v1.1 (v1 frozen W2-0; v1.1 additive, 28 Nov)

**Versioning.** v1.1 only **adds** fields, event kinds and message types; nothing of v1 is renamed, removed or retyped,
so a v1.0 client that ignores unknown fields and unknown `t` values keeps working (checked: `web/app/src/pages/arena/
frames.ts` and the Unity Arena Core parser read `schema/examples/frames-v1.1.jsonl` in their tests). The snapshot's
integer `v` stays `1`; the new `"schema": "frames/1.1"` names the minor. Marked **v1.1** below.

`wss://arena.example.invalid/v1/watch/{rid|world_id}?from_beat=<b>` — WebSocket, text messages, one JSON object each.

**Why WebSocket (not SSE):** docs 04 §7, 08 §3 and the W6 `ArenaBridge.jslib` already assume `wss`; the Byte arena tab
embeds our page in an iframe, where both work, but WebSocket gives one socket for frames and caster cues and lets the
client say where to resume (`from_beat`) without a reconnect URL dance. The internal house-agent stream stays SSE
(doc 07 §3), where the consumer is a server.

**Read-only.** The server ignores anything the client sends except a `{"t":"resume","beat":b}` message. No auth (the
stream carries only what the broadcast shows). Never contains salts, keys, tokens, or a beat's intents before that
beat's reveals landed (AR-08).

## Units
- Positions: **mm**, `i32`, rush-core world axes (X east, Y up, Z north). Feet position.
- Yaw: **`yaw256`, `u8`** (256 steps per turn; rush-core `MotorState.yaw`). *Doc 04 §7 said u16; the code is u8.*
- Ticks: the World tick (30 Hz). Time on screen = tick / 30.

## Messages (server → client)

### `snapshot` — first message on connect (and after a `resume`)
```json
{"t":"snapshot","v":1,"schema":"frames/1.1","world":"01J…","match":"9fQ…","format":"league","rounds":"full",
 "round":2,"round_name":"Goo Tower (Survival)","mode":"survival","map_key":1,"beat":9,"tick":4321,
 "seats":[{"slot":0,"id":"byte-7a1","name":"Byte","kind":"BYTE","color":3,"alive":true,"out":false}],
 "world_bytes":"<base64 canonical World at the open beat's gate>","odds":{"byte-7a1":2.4}}
```
- There is **no `frames` field** (an early draft had one): the ring's messages of beats ≥ `from_beat` (frames,
  events, beats, verifies, …, up to the last 10 beats) follow the snapshot in their original order.
- `world_bytes` lets a client derive hazard and lid states exactly (a C# decode, or `rush_core.wasm`); clients that
  don't can ignore it (doc 08: the browser never simulates players).
- **v1.1** `schema`; `odds` = the primary Market's odds per seat id now: Champion's, else FinalWinner's when Champion
  has no pool (`{}` when neither has one; see `market`).

### `frame` — one per tick of a beat, sent as a burst once `advance_beat` landed (W2-D-05)

At `advance_beat` the chain fixes the beat's intents (`cur_intents`); the gateway previews the beat with the same rule
at that moment, while the bridge cranks it on chain (≈ 2–3 s), so frames are not delayed by the cranks.
```json
{"t":"frame","tick":4322,"beat":9,"pending":false,
 "p":[[slot,x_mm,y_mm,z_mm,yaw256,motor,state], …],
 "lids":"<base64>"}
```
- `p`: active slots only, slot order. `motor` = rush-core `MotorState.flags` (1 GROUNDED, 2 DIVING, 4 DIVE_LANDING,
  8 RESPAWNING, 16 STUMBLING, 128 BOT). `state` = rush-core `SlotRules.flags` (`sf`: 1 IN, 2 OUT, 4 DONE, 8 QUALIFIED,
  16 ELIMINATED, 32 AGENT).
- `lids` (Lid Flip only, else absent): one nibble per lid in grid order (low nibble first), the value is rush-core
  `hazards::lid::LidState as u8`: 0 Idle (solid), 1 Lit (warning), 2 Flipped (open), 3 Retired, 4 RetireWarn.
  Several lid grids are concatenated in hazard order. ≤ 225 lids per grid → ≤ 113 bytes.
- `pending: true` = `advance_beat` had not landed 3 s after the beat closed; frames went out from the preview with the
  gateway's own validated intents. A later `verify` (or `reload`) settles it.

### `event`
```json
{"t":"event","tick":4330,"kind":"checkpoint|qualify|eliminate|fall|star|finish|round_end|round_start|champion|bump|lid_open|near_miss|chaos","a":3,"b":5}
```
- `a` = the actor slot; **`a: 255` = no actor** (e.g. `round_end`, `chaos`); `champion` has `a: null` when the match
  ended without one (aborted). `b` absent when there is no second actor.
- v1 kinds (from the engine's round events): `checkpoint`, `qualify`, `eliminate`, `fall` (knocked out of the
  round's play: fell / goo), `star` (Skill score), **`finish`** (crossed the finish line: race), `round_end`,
  `round_start`, `champion` (after the last beat).
- `round_start` **v1.1**: `{"t":"event","tick":4322,"kind":"round_start","map_key":1,"round":2,"mode":"survival",
  "variant":0,"world_bytes":"<base64>"}`. `tick` is the **real tick** (v1 sent a hardcoded 0): the tick of the
  round's first frame, which follows it. `world_bytes` = the World after that tick (round params, variant, hazard
  seed, round start, drop queue), so a client that connected in an earlier round poses this round's hazards exactly.
  v1 clients placed round_start "at the next frame": that stays true.
- **v1.1 derived kinds.** Pure functions of the previewed World sequence (rush-core unchanged), derived from each
  beat's gate World, so every retry and every `/replay` re-derives them byte for byte (tested over a whole match):
  - `bump` `{"a":1,"b":3}`: two players start touching (capsules overlap as `world::separate` pushes them apart:
    horizontal distance < 2 r, |dy| < 1 m); `a` = the faster one (horizontal speed; tie → lower slot), `b` = the one
    bumped. One event per contact: they must part by 2 r + 200 mm before the pair can bump again.
  - `lid_open` `{"a":2,"lid":23}` (Lid Flip): the lid under `a`'s feet flipped open (`lid` = index in `frame.lids`
    order).
  - `near_miss` `{"a":0,"lid":12}` (Lid Flip): a lid `a` stepped off at most 15 ticks (0.5 s) earlier flipped open
    while `a` stands on a solid lid. Only steps seen in the same beat count.
  - `chaos` `{"a":255,"drop":"lid_frenzy","name":"Lid Frenzy","index":0,"at":175}`: a bought Chaos Drop entered
    the World at this tick (the first tick of the beat whose `advance_beat` cut took it); `at` = its effect tick
    (tick + 23 ticks of telegraph). The purchase itself is the `chaos` message.

### `beat` — a decision window opens
```json
{"t":"beat","beat":10,"phase":"decide","deadline_s":10,"thoughts":[{"slot":3,"text":"Going for the NE lids."}],
 "tick":4380,"world_bytes":"<base64>"}
```
`thoughts` are the previous beat's (shown while deciding); the current beat's intents are never sent here.
**v1.1** `tick` + `world_bytes`: the gate World this beat runs from (the beat's first frame is `tick + 1`), on every
`beat` message, so round params, the drop queue and reactive state are exact at every decision beat. Beats without
decisions (outside RUSH) send no `beat` message, as in v1.

### `chain` — chain progress for the "✓ on Solana" ticker
```json
{"t":"chain","kind":"commit|reveal|advance|settle|abort|crown","beat":9,"slot":3,"tx":"5Kx…"}
```
`slot` only for commit / reveal; `settle` and `abort` carry no `beat`. `crown` is reserved and never sent as a `chain`
kind: v1.1 has the `crown` message. `abort` (bridge-api v1.2 `Aborted`): the match was aborted on chain; no champion, no
more beats.

### `verify` — preview vs chain after each beat
```json
{"t":"verify","beat":9,"tick":4380,"hash":"8b36ca959ffbd27f","ok":true}
{"t":"verify","beat":9,"tick":4380,"hash":"<preview hash>","ok":false,"unverified":true}
```
`unverified: true` (review G3): the chain had already moved past this beat's gate when the gateway read it (a
watchdog advanced the next beat). Not a P0; the next beat's `verify` covers both.

### `reload` — P0: the chain disagreed with the preview; the chain wins
```json
{"t":"reload","beat":9,"tick":4380,"hash":"<chain hash>","world_bytes":"<base64>"}
{"t":"reload","beat":9,"tick":4380,"hash":"<chain hash>","world_bytes":"<base64>","resync":true}
```
`resync: true` (review G3): not a P0 — the chain was more than a beat ahead of the gateway (beats it never saw), so
the gateway took the chain World; beats up to the next `beat` message were not previewed.
The client drops buffered frames after `tick` and resyncs to the next snapshot-like state carried here.

### `caster`
```json
{"t":"caster","action":"call_highlight|focus","highlight":"h17","focus":3,"by":"BYTE|HOUSE"}
{"t":"caster","action":"line","of":"pass|call_highlight|focus|predict_winner|predict_next_out","line":"Nell clings on!","by":"BYTE|HOUSE"}
```

### `market` (read-only) — v1 shape, **v1.1** fields; `market_book` — **v1.1**
```json
{"t":"market","beat":12,"k":0,"market":"champion","status":"open","pool":"4000000",
 "stake":["3000000","1000000","0","0","0","0","0","0","0","0","0","0"],"bets":2,"label":0,
 "odds":{"byte-7a1":1.333,"house-bolt":4.0}}
{"t":"market",…,"status":"paid","label":1,"winners":["house-nell"],"refund":false}
{"t":"market_book","beat":12,"k":2,"market":"qualify_1",…,"odds":{"house-nell":1.8}}
```
One message per Market of the match (`k` 0 Champion, 1 FinalWinner, 2..4 Qualify(1..3); markets.md §2):
- **`t: "market"` is only ever the primary Market**, the one whose odds are THE odds: Champion when its pool is
  non-zero, else FinalWinner when its pool is non-zero (the same rule as the snapshot's and the caster view's `odds`).
  A v1.0 client keeps the odds of the last `market` message, so it always shows the primary Market's.
- **Every other Market is `t: "market_book"`** (same fields), which v1.0 clients ignore. Within one batch the primary
  goes last. When the primary changes (Champion gets its first bet after FinalWinner had one), the new primary is sent
  as `market`.
- Source: the Market accounts on the rollup (`ARENA_ER_RPC_URL`, the 5 accounts the bridge's `MarketsOpened` push
  names), read after each beat **off the beat's critical path** (its own task, one read in flight, dropped after
  250 ms: a slow RPC delays odds, never a beat; skipped when no `MarketsOpened` is known), and the bridge's
  `MarketsSettled` push. Sent when a Market changed, and again at least every 9 beats so the 10-beat ring always holds
  the odds. Best effort: `market` / `market_book` may arrive between other beats' messages.
- **After a gateway restart the odds are empty until the markets settle:** the Market keys come only from the live
  `MarketsOpened` push (sent once, at create), which a restarted gateway did not receive; they are not stored. The
  `MarketsSettled` push still gives the final markets.
- `odds` (v1 shape, numbers only) = payout per staked unit if that seat wins, `pool / stake[slot]`, 3 decimals
  rounded down; seats nobody backs are absent (for Qualify it is only an estimate: several winners). `pool` / `stake`
  are u64 strings of micro-RUSH: **devnet test chips, no real-money value**. `label` and `status` as markets.md §3.1.
  `winners` / `refund` once settled. Without a rollup reader the gateway sees only the settled markets.

### `chaos` — **v1.1**: a Chaos Drop was bought
```json
{"t":"chaos","beat":40,"index":0,"drop":"lid_frenzy","kind_id":1,"name":"Lid Frenzy","buyer":"<wallet b58>","tick":5123,"beat_seen":41}
```
From the bridge's `DropBought` push (markets.md §9.3): `buyer` = the wallet that bought it, `tick` = World tick of
the purchase, `beat_seen` = `Arena.beat` when the bridge saw it. The drop enters the World at a later beat start
(event kind `chaos`). Drops are map-wide: the buyer never chooses a target.

### `crown` — **v1.1**: the match settled
```json
{"t":"crown","stage":"settled","champion":1,"id":"house-nell","name":"Nervous Nell","tx":"<finalize tx>"}
{"t":"crown","stage":"vault","champion":1,"id":"house-nell","name":"Nervous Nell","asset":"<Crown b58>","vault":"<ArenaVault b58>","tx":"<mint tx>"}
```
`settled`: the bridge's `Settled` push (the match finalized with its receipt; `tx` = the finalize transaction, the
same as `chain` `settle`). `vault`: the bridge's `CrownToVault` push (W3c: an agent champion's Crown minted to the
ArenaVault; `tx` empty when the finalize's Magic Action minted it). `champion` / `id` / `name` absent when unknown.

### `radio` — **v1.1**: a house agent's line
```json
{"t":"radio","beat":17,"slot":1,"from":"house-bolt","text":"Going down, Byte."}
```
The `say` lines of the beat that just resolved, house seats only (moderated by the house runner, ≤ 120 chars), sent
after the beat's frames. Byte seats' lines are not broadcast. Like `thoughts`, never before the beat resolved.

## Ordering guarantees
- `frame.tick` strictly increases within a connection, except after `reload`. Ticks are one counter for the whole
  match: they keep increasing across rounds (they do **not** restart per round).
- For beat `b`: `beat(b)` → `frame×n` (+ `event`s interleaved by tick) → `verify` or `reload` (after the chain's
  `GateReached`). `chain` messages are confirmations for the ticker: best effort, they may arrive before or after
  their beat's frames (W2-D-17).
- Frames are a pure function of the preview World, so `/replay` re-derives every streamed frame byte for byte
  (tested over a whole match).
- Beats cover the whole match (G-1): outside RUSH (intro, countdown, results, intermission) beats have no decisions
  (`beat.phase` is not `decide`) but still carry frames.
- The server keeps the last 10 beats of frames per world (highlight replays, `resume`).
- **v1.1:** `round_start` comes right before its round's first frame; derived events are interleaved by tick like
  v1 events; `radio` comes after a beat's `verify`; `market` / `market_book` are best effort (a spawned poll: they may arrive after the next beat's messages); `chaos` and `crown` (bridge pushes) are best effort
  like `chain`.

## Changelog
- v1 (W2-0): frozen.
- **v1.1 (28 Nov, additive):** `world_bytes` + real tick (+ `round`, `mode`, `variant`) on `round_start`; `tick` +
  `world_bytes` on `beat`; derived kinds `bump`, `lid_open`, `near_miss`, `chaos`; messages `market` (v1.1 fields; primary
  Market only), `market_book`, `chaos`, `crown`, `radio`; snapshot `schema`, `odds`. Doc fixes (A6-spectator §4): no `frames` in the snapshot, ticks
  increase across rounds, `finish` listed, `a: 255`. Fixture: `schema/examples/frames-v1.1.jsonl` (written by
  `ARENA_WRITE_FIXTURES=1 cargo test --test frames_v11`).
