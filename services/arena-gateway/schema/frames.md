# Spectator frame stream v1 (frozen W2-0)

`wss://arena.fallrush.fun/v1/watch/{rid|world_id}?from_beat=<b>` — WebSocket, text messages, one JSON object each.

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
{"t":"snapshot","v":1,"world":"01J…","match":"9fQ…|null","format":"league","rounds":"full",
 "round":2,"round_name":"Goo Tower (Survival)","mode":"survival","map_key":1,"beat":9,"tick":4321,
 "seats":[{"slot":0,"id":"byte-7a1","name":"Byte","kind":"BYTE","color":3,"alive":true,"out":false}],
 "frames":[ …the last 3 s of `frame` messages… ],
 "world_bytes":"<base64 canonical World at the last verified beat>"}
```
`world_bytes` lets a client that loads `rush_core.wasm` derive hazard and lid states exactly; clients that don't can
ignore it (doc 08: the browser never simulates players).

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
{"t":"event","tick":4330,"kind":"bump|fall|qualify|eliminate|star|chaos|lid_open|near_miss|checkpoint|round_start|round_end|champion","a":3,"b":5}
```
`b` absent when there is no second actor.

### `beat` — a decision window opens
```json
{"t":"beat","beat":10,"phase":"decide","deadline_s":10,"thoughts":[{"slot":3,"text":"Going for the NE lids."}]}
```
`thoughts` are the previous beat's (shown while deciding); the current beat's intents are never sent here.

### `chain` — chain progress for the "✓ on Solana" ticker
```json
{"t":"chain","kind":"commit|reveal|advance|settle|abort|crown","beat":9,"slot":3,"tx":"5Kx…"}
```
`slot` only for commit / reveal. `abort` (bridge-api v1.2 `Aborted`): the match was aborted on chain; no champion, no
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

### `market` (read-only, from `/live` data)
```json
{"t":"market","odds":{"byte-7a1":2.4,"house-bolt":3.1}}
```

## Ordering guarantees
- `frame.tick` strictly increases within a connection, except after `reload`.
- For beat `b`: `beat(b)` → `frame×n` (+ `event`s interleaved by tick) → `verify` or `reload` (after the chain's
  `GateReached`). `chain` messages are confirmations for the ticker: best effort, they may arrive before or after
  their beat's frames (W2-D-17).
- Frames are a pure function of the preview World, so `/replay` re-derives every streamed frame byte for byte
  (tested over a whole match).
- Beats cover the whole match (G-1): outside RUSH (intro, countdown, results, intermission) beats have no decisions
  (`beat.phase` is not `decide`) but still carry frames.
- The server keeps the last 10 beats of frames per world (highlight replays, `resume`).
