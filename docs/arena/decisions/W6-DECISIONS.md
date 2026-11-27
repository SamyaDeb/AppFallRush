# W6 decisions (Arena Spectate)

Process: for each decision, one advocate per option argued from the code (file:line), then a red team attacked the
options. Its lenses were Byte capture, background tabs, size, the identity rule, phone reuse, the schedule and claim
honesty. A judge chose on the evidence and spot-checked it, and the lead decided. The run was the
`w6-design-debate` workflow on 27 Nov, with 9 agents. The lead accepted every row as judged unless a **Lead** line says
otherwise.

| ID | Decision | Chosen (short) |
|---|---|---|
| W6-00 | Is 3D the watchUrl by 29 Nov 02:00? | **Lead/Akash (27 Nov): 3D is what Byte shows.** 2D is the in-page fallback only (no WebGL, context lost twice, `?view=2d`). The judge's three gates (GPU capture T2–T4, size ≤ 15 MB, main-build hash identical) stay as checks that must pass, not as a switch to 2D |
| W6-01 | JS → Unity delivery | pull drain of raw UTF-8 JSON records (the fr_drain_worlds pattern); no SendMessage, no int packing |
| W6-02 | Frame-source interface shared with the phone | bytes-only IArenaFrameSource + a shared ArenaStream (epochs, dedupe) → IArenaSink |
| W6-03 | Hazards in 3D | the game's C# HazardSet path + an arena-local World decode; Final lids from the frame nibbles + a parity counter; needs world_bytes on round_start / beat (Track C) |
| W6-04 | Director drama scoring | lookahead rules over the buffered burst + the gateway's fixed drama table |

## W6-00: Cross-cutting gate: whether 3D is the watchUrl by 29 Nov 02:00 IST at all (red team blocker)

**Lead (27 Nov, Akash's call):** overruled. In Byte we show the 3D match. The 2D page is the automatic fallback inside the same page (W6-00's gates become pass criteria for 3D: if the GPU capture test fails in Byte, we tell Akash at once and fall back to 2D for that run).

**Options:** (a) Commit to 3D as the watchUrl now. (b) The 2D board is the default watchUrl and 3D is promoted only after it passes measured gates.

**Chosen:** (b).

The 2D board (web/app board.ts + core.ts) is the watchUrl until three gates pass:
- T2-T4 GPU capture test of a Unity WebGL page in Byte's capture tab, at 720p/30 and with the tab backgrounded for 5 min, watching memory as well as correctness.
- An empty-scene ArenaSpectate size probe, with FallRush.Client referenced, of 15 MB Brotli or less.
- The main-build hash diff from W6-01 is identical.

The W6-01/02 Core work is not wasted either way, since Android reuses it.

**Evidence:** - 08-SPECTATOR.md:17: WebGL/GPU support in the capture tab and headless renderer is undocumented and should be tested on day 1, keeping the 2D fallback.
- 08-SPECTATOR.md §2: today's build is about 22-24 MB against the 15 MB target.
- FallRush.Client.asmdef references Netcode, Cinemachine, URP and TMP (spot-checked), so the size cut is real work.
- Summed W6-01, 02, 03 and 04 cost is about 3-4 days against about 1.5 days left.

**Red team's best objection:** 'Shipping 2D first undercuts the point of W6 (3D with Fall Rush art) and Byte's audience sees a lesser product.'

**Answer:** A 3D page that fails capture, is over budget, or is wrong after round 1 is worse on stream than a correct 2D board.

The gates are cheap, a few hours, and decide on facts. The same Core (stream, epochs, director) drives both, and the watchUrl switch is a config flip, not a rebuild.

**Revisit when:** As soon as all three gates pass, flip the watchUrl to 3D. If the GPU capture test fails, 3D stays a highlight-clip and replay tool off-stream.

**Requests it implies:** Track C:
- The W6-03 world_bytes-on-round_start/beat change, which decides 3D correctness past round 1.

W6 build owner:
- Run the GPU capture test and the empty-scene size probe first.

Byte liaison:
- Confirm capture-tab GPU behaviour and safe zones.

## W6-01: How the WebGL spectator gets the gateway stream from JS into C#

**Options:** (1) Push: SendMessage("ArenaSpectate","OnFrames", jsonBatch) every 100 ms, C# parses JSON. (2) Pull: JS packs frames into int32 records in a C#-owned heap buffer, plus a separate JSON channel for rare messages. (H) Judge hybrid: pull like option 2, but what crosses is the raw gateway JSON as UTF-8 bytes in one ordered stream, parsed by a single C# parser that Android also uses.

**Chosen:** H, a pull drain of raw UTF-8 JSON messages, one ordered channel.
- arena-bridge.js owns the WebSocket, reconnect with backoff, and the 10-beat ring. Ring entries are the message text exactly as received, in arrival order, snapshot/reload/event/beat/verify included.
- Each Update, C# calls ArenaBridge.jslib ar_drain(byte[] buf, int cap, int maxMsgs), a copy of the fr_drain_worlds pattern (FallRushChain.jslib:85-87). It writes records of [i32 len][i32 connGen][f64 recvMs][len bytes UTF-8] with TextEncoder.encodeInto into a fresh HEAPU8.subarray each call.
- One allocation-light C# byte-span parser in Arena/Core turns the bytes into pooled typed messages. Android feeds the same parser the UTF-8 bytes ClientWebSocket already gives it.
- No SendMessage, no int packer, no second decoder.
- While the tab is hidden, nothing crosses into C#, so nothing piles up in the managed heap. JS only compacts the ring: it keeps everything from the latest snapshot/reload and the last 10 beats.
- On return, Core drains in chunks capped per Update and skips frame bodies older than the live beat before parsing p[]. It then jumps to the live playback point.
- Nothing is gated on document.hidden. The JS ring only stops growing.

**Evidence:** Spot-checked:
- frames.md:1 'frozen W2-0' JSON text. :24 snapshot.frames carries nested p arrays, so C# needs a JSON p parser anyway, which sinks option 2's 'no JSON for frames in C#'. :77-80 and :97-98 order reload/verify against frames, so a single ordered channel is required (red team's objection to option 2 holds).
- FallRushChain.jslib:85-87: the fr_drain_worlds(ptr,cap,maxItems) pull pattern already ships.
- No SendMessage anywhere in Scripts or Plugins (grep, confirmed).
- RushCoreWasm.jslib.meta has only a guid, so default PluginImporter settings apply and a new jslib must have its include settings constrained explicitly.
- frames.rs:57-63: active slots only, MAX_PLAYERS 12, so the whole backlog is tens of KB per beat. Throughput does not decide this; ordering, GC while hidden, and one decoder do.
- Arena/Core asmdef now exists with noEngineReferences=true and defineConstraints 'UNITY_EDITOR || FALLRUSH_ARENA'.

**Red team's best objection:** Red team on option 1, which applies to any JSON-in-C# path: 'hand-written parser must handle full string escaping and \u in thoughts, rate it ~300 lines with fuzz tests', and 'the identity rule is not mechanically enforced: an unconstrained jslib ships in every WebGL build.'

**Answer:** Parser: accepted at about 300 lines. Fixtures come from gateway /replay byte-for-byte frames plus a fuzz pass. Strings are materialised only for the rare fields (thoughts, seat names, ids). Frames decode straight into pooled int[12*7] records, so there is no per-frame GC.

Identity: the risk is real for both options, and my answer is mechanical, not assertion.
(a) ArenaBridge.jslib lives under Scripts/Arena/WebGL. Its .meta sets the PluginImporter define constraint FALLRUSH_ARENA, or Build.WebGLSpectate injects it from outside Assets.
(b) arena-bridge.js goes in a spectator-only WebGLTemplate, never in StreamingAssets.
(c) ArenaSpectate.unity is never in the main scene list.
(d) A required gate: build main WebGL at the pre-W6 commit and at the W6 head, and diff the SHA-256 of Build/*.data, *.wasm, *.framework.js and *.loader.js. The W6 merge is blocked unless they are identical.

Option 2's ordering hole (frames in one queue, reload in another) is avoided entirely because there is one queue.

**Revisit when:** - The spectator profiler shows the C# parse above 1 ms per Update at 30 fps capture, or GC spikes during catch-up. Then move frame bodies only to option 2's int packing, keeping the same ordered stream with interleaved records.
- The gateway moves to a binary frame format.
- MAX_PLAYERS grows well past 12.

**Requests it implies:** Track C:
- Keep frames.md v1 field order frozen; changes are additive only.
- Publish one full-match /replay JSON dump (all message types including reload and resync) as a golden fixture for Arena/Core tests.
- No transport change needed.

Mobile:
- The Android ClientWebSocket receive loop (thread pool) appends the same [len][connGen][recvMs][utf8] records to a lock-protected ring, increments connGen on every reconnect, and is drained only on the main thread.

Core/W6 build owner:
- Add the main-build hash-diff step as a merge gate.
- Build.WebGLSpectate owns the template and the plugin include.

## W6-02: The platform-neutral frame-source interface in Scripts/Arena/Core (IArenaFrameSource), shared by WebGL and the Android ClientWebSocket app

**Options:** (a) Push events raised by the source (OnFrame/OnEvent callbacks). (b) Separate drains per message type (frames vs events/rare JSON). (c) Red team's 9 requirements: one ordered pull stream, epochs, pending and recvMs carried through, control methods, blittable or pooled frame records, raw world_bytes passthrough, no UnityEngine, no visibility API.

**Chosen:** (c), made concrete in two layers to match W6-01.

Layer 1, per platform (bytes only):
`interface IArenaFrameSource { ArenaLinkState State {get;} int LastBeat {get;} int ConnGen {get;} void Connect(string url, int fromBeat); void Resume(int beat); void Close(); int Drain(byte[] buf, int cap, int maxMsgs); }`
- Drain is main-thread only and returns bytes written as [i32 len][i32 connGen][f64 recvMs][utf8 msg] records.
- Implementations: WebGLArenaSource (jslib, in a separate FallRush.Arena.WebGL asmdef with the FALLRUSH_ARENA constraint), ClientWebSocketArenaSource (Android, also usable in the editor), and FileReplaySource (tests, /replay fixtures).

Layer 2, shared in Core (ArenaStream):
- Parses the records and assigns an epoch that increments on a snapshot, a reload, or a connGen change.
- Drops frames that are stale or a duplicate (tick <= last tick in the same epoch, or after a reload's tick).
- Treats round_start's tick:0 as 'at the next frame', not as a position in the tick order.
- Delivers to `IArenaSink { OnSnapshot, OnFrame(in FrameRec), OnEvent, OnBeat, OnVerify, OnReload, OnChain, OnCaster, OnMarket }` in wire order.
- FrameRec is pooled: Epoch, Tick, Beat, Pending, RecvMs, Count, int[12*7] P, and a byte[] lids slice with its length.
- Snapshot and Reload carry the raw world_bytes byte[], plus round_start's world_bytes if Track C adds it.
- Time comes from an injected IArenaClock.NowMs. Core exposes LagTicks = latest buffered tick minus playback tick, and never visibility.
- Core keeps noEngineReferences=true and defineConstraints 'UNITY_EDITOR || FALLRUSH_ARENA'. The phone build sets FALLRUSH_ARENA.

**Evidence:** Spot-checked:
- client-unity/Assets/_Game/Scripts/Arena/Core now has FallRush.Arena.Core.asmdef (references [], noEngineReferences true, defineConstraints 'UNITY_EDITOR || FALLRUSH_ARENA', autoReferenced true) and ArenaConstants.cs (MaxPlayers 12, TicksPerSecond 30, flag constants). IArenaFrameSource.cs is not written yet.
- frames.md:97 says ticks reset after reload; frames.rs:93 hardcodes round_start tick 0; frames.md:47-48 defines pending; frames.md:79-80 says reload drops buffered frames after tick.
- WsChainTransport (ClientWebSocket) and BundleChainTransport (jslib) already share one drain contract (IChainTransport.DrainWorlds), so this shape has shipped on both paths before.

**Red team's best objection:** From the red team's option-2 critique, applied to the interface: 'an epoch counter is needed on every record and every JSON message, or C# can drain a frame that a reload already invalidated, or apply events out of order.' A push or callback interface would also tempt the Android source to call into Core from thread-pool threads.

**Answer:** There is one ordered byte stream, and the epoch is assigned by the shared ArenaStream rather than by each source. It is derived from snapshot, reload and connGen, so the same rule invalidates stale frames on both platforms and is tested once with /replay fixtures that include reload and resync.

Pull-only Drain, called from the owner's Update, guarantees the core is never touched off the main thread. connGen in every record is the only thing a source must get right.

pending travels into FrameRec, so the renderer can badge preview frames 'unverified' until verify ok. A reload rewinds to the reload's tick in the new epoch.

**Revisit when:** - The gateway adds a binary or delta format.
- Android needs background playback with the app paused, which would mean a service-side ring.
- A second consumer, such as a web 2D board via WASM, wants the same Core. Then reconsider whether ArenaStream should be generated from frames.md.

**Requests it implies:** W6 (now):
- Write IArenaFrameSource, ArenaStream, IArenaSink and FrameRec as above, with FileReplaySource-driven EditMode tests (reload mid-burst, resume overlap, resync, round_start tick 0).
- Set Core's autoReferenced to false so main-game code cannot start depending on it by accident.

Mobile:
- Implement ClientWebSocketArenaSource to this contract and set FALLRUSH_ARENA in the Android player's scripting defines.

Track C:
- None required.
- Optional: stamp a gateway 'seq' on every message so connGen dedup can be cross-checked.

## W6-03: Where the spectator's hazard, lid and reactive state comes from

**Options:** (1) Gateway adds a per-frame dyn field (platform and door offsets, tile and block bitsets, angles, drops) from pose_scene. (2) rush_core WASM (browser) or rush-core-ffi (Android), reading rc_hazards/rc_lids at the playback tick from world_bytes. (3) C# MapInfo.BuildHazards + HazardMath at the playback tick, round params and reactive state decoded from world_bytes, lids from nibbles. (H) Judge hybrid: option 3 as the base, plus a small mandatory additive Track C change, with option 1's per-frame reactive bitsets as the follow-up.

**Chosen:** H, option 3 base, no WASM or FFI in the spectator or on the phone.

Timed hazards:
- Built from a HazardSet created per round with MapInfo.BuildHazards(RoundParams).
- Posed by HazardViewDriver.Update(hz, t, reduced), a plain sealed class that the arena asmdef instantiates.
- Reactive views fed through ReactiveViews.PracticeSource. Both take t = playback tick minus RoundStartTick.

Round params, reactive state and drop queue:
- Decoded by an arena-local copy of WorldView's header, reactive and drop-queue offsets plus OnChainReactiveFeed's decode (about 150 lines). Do NOT reference FallRush.OnChain.
- ChaosDropFx.Queue is set from the decoded drop queue.

Final lids:
- Drawn by ArenaLidGridView, an arena-asmdef copy of LidGridView whose Pose takes the frame's nibbles (the program's own pose_scene) instead of computing LidStates.
- Every Final frame also runs a parity counter comparing C# LidStates with the nibbles, as a live drift detector.

Stars come from star events between world_bytes refreshes.

**Evidence:** Spot-checked:
- frames.rs:92-94: round_start carries only map_key with tick 0, and grep shows world_bytes only in snapshot (view.rs:294) and reload (arena.rs:936,1008). So for every option, every round after the one you connected in is posed with stale variant, seed and round_start unless Track C changes something. The red team's blocker is confirmed.
- WorldView.cs:13: Size 2037 B, so about 2.7 KB in base64.
- HazardViewDriver.cs:23,182 is a sealed plain class with Update(HazardSet,double,bool), reusable without edits.
- ReactiveViews.cs:197 has a public PracticeSource Func<(HazardSet,double)> hook, reusable without edits.
- LidGridView.cs:25,184-214 is sealed, and Pose computes HazardMath.LidStates plus ChaosDropFx.ApplyFrenzy internally with no override hook. A nibble-driven view must be an arena-local copy (red team confirmed).
- FallRush.OnChain.asmdef references Client, FeelLab, Netcode, InputSystem, TMP and UI. Referencing it would break spec 08 §2's exclusions, so copy the decoders.
- StreamingAssets already holds rush_core.wasm 330,420 B plus fallrush-chain.js 386 KB and fallrush-tee.js 320 KB, which every build copies. Option 2 has no real size edge, and the spectator build should strip them.
- P1 proof (cited, not re-run) puts C#-vs-core hazard error at 3.2 mm or less, with 0 discrete mismatches.

**Red team's best objection:** Red team: 'Not bit-exact, two implementations. Mid-round Chaos Drops (drop_queue) and crumble or star state are invisible until the next world_bytes, so the view can show a frenzy late or a tile intact that the chain already broke. Option 1 is the most honest.'

**Answer:** Agreed that option 1 is the most honest long-term path. It is also the one that puts the most new Rust on a frozen-contract gateway with about 1.5 days left, so it is the follow-up, not the base.

The gap is closed in layers:
(a) world_bytes on every round_start and beat message makes round params, drop queue and reactive state exact at every beat boundary, at most about 10 s and one burst stale.
(b) In the Final, the decisive round, lids come from the program's own nibbles, not C#.
(c) A parity counter compares C# lid states with the nibbles on every Final frame and reports mismatches, so drift is measured, not assumed.
(d) Within a burst, only crumble and block solidity can lag. That is the precise thing option 1's 16-byte tile and block bitset ('rx') would fix, and it is the first follow-up ask.

Timed hazards are pure functions of (def, variant, seed, t), so backgrounding and catch-up need no replay.

**Revisit when:** - If Track C cannot ship world_bytes on round_start by about 28 Nov 18:00 IST, the 3D view is only correct for the round it connected in. The 2D board stays the watchUrl and 3D is shown only for round 1 or not at all.
- If the Final parity counter is above 0 in the T-tests, or crumble lag is visible on the Final in rehearsal, ask for the per-frame rx bitsets now.
- After 29 Nov, migrate to option 1 (a dyn field built from the rc_hazards 24 B record builder) as the exact path.

**Requests it implies:** Track C (MUST, today; additive frames.md v1.1, old clients ignore it):
1. Add world_bytes (canonical World, about 2.7 KB base64) to the round_start event and to every beat message.
2. Give round_start its real tick instead of the hardcoded 0 at frames.rs:93, and add mode and variant fields for readers that skip world_bytes.

Track C (SHOULD, next):
3. Add a per-frame 'rx' field: base64 tile_solid and block_solid bitsets (16 B or less) from the same pose_scene call that lids already uses.

Core:
- None. No new rc_ exports and no hazard-maths change without re-running the hazcmp parity check.

Mobile:
- Reuse FallRush.Shared hazards plus the arena decoders. No rush-core-ffi .so is needed for spectating.

W6 build:
- Build.WebGLSpectate moves StreamingAssets/rush_core.wasm, the chain/tee JS, rcvectors and the chain folder aside for the spectator build only, then restores them.

## W6-04: How the director camera picks shots

**Options:** (1) Fixed per-event weights (the gateway drama table) plus first-match threshold rules (lid Lit under an agent, rival within 1.5 m, goo edge). (2) A continuous predictive drama score per agent with hysteresis. (H) Judge hybrid, the red team's proposal: option 1's ordered rule chain, driven by lookahead over the already-resolved buffered burst.

**Chosen:** H. ShotDirector sits in Arena/Core, pure C#, no hazard dependency. It re-evaluates every frame, keeps cuts at least 2 s apart, and allows a hard cut for knockouts. Rules, first match wins:
1. The caster's focus agent.
2. A scheduled knockout: an eliminate or fall event in the same epoch within the next 2.5 s of playback. Cut to that agent so that cut + 2 s covers the event tick; a knockout may break the 2 s gap once.
3. A qualify or finish within 2.5 s of playback.
4. Two non-bot agents within 1.5 m of each other in the current frame. Tie-break: higher drama of their next event, then lower slot.
5. The leader.
6. A wide shot (always for the Final opening, per spec).

Other details:
- The 'hunt/bait intent' clause is dropped for v1.
- The decision-window replay ranks with the gateway's fixed table (eliminate 0.9, fall 0.6, qualify 0.5, star 0.3, bots skipped), so the live cut and the replay pick agree.
- Frames with pending:true may be used for lookahead. On reload the director resets with the new epoch, and the shot carries the unverified badge.

**Evidence:** Spot-checked:
- arena.rs:1058-1073: fixed drama table, Bot seats skipped, Highlight{id 'h{hl_seq}', kind, actors, drama, beat}. There is NO tick and the id is not on the wire.
- byte.rs:391-398: the caster publishes call_highlight with only that id, so the client cannot resolve 'h17' today (red team confirmed).
- frames.md: each beat's frames and events arrive as one burst before playback (W2-D-05), so future event ticks are known exactly and no prediction is needed.
- LidGridDef LitTicks 30 (1 s) is shorter than the 2 s cut gap (cited by both sides), so threshold-on-Lit alone is late. A lid knockout is a fall or eliminate event, which the lookahead already schedules.
- Arena/Core asmdef references nothing, and these rules need only frames and events, so the director stays engine-free and Android-reusable without pulling in a HazardSet.

**Red team's best objection:** Option 2 advocate: 'Threshold rules fire too late: the lid is Lit only 1 s, the cut gap is 2 s, so the camera lands on the knockout after it happened. Fixed weights can't rank two agents both in danger.'

**Answer:** Lookahead makes the timing exact instead of predicted. Every knockout in the burst is a known (tick, slot) before playback reaches it, so the director schedules the cut 2-2.5 s early, which is earlier than any time-to-flip score could. It works on every map, not just where the client HazardSet is right (after round 1 that depends on the W6-03 Track C fix).

Two agents in danger are ranked by the drama weight of their upcoming events, then by which comes sooner, which is deterministic and testable as exact shot lists.

Hysteresis is unnecessary: the mandated 2 s gap already stops ping-pong, and both designs are stateless on return from the background.

The live tail (frames past the burst, if any) falls back to rules 4-6.

**Revisit when:** - Rehearsal footage shows dull stretches with no events in the lookahead window, such as long race beats. Then add one continuous term (distance-to-goo or progress gap) as a tie-break, not a new model.
- The gateway starts emitting bump, near_miss or chaos events. Add rows to the same table.
- Intent data becomes streamable after reveal, which would restore the hunt/bait clause.

**Requests it implies:** Track C (additive, small):
- Put the highlight id and drama on the event message that created it, e.g. {"t":"event",…,"kind":"eliminate","a":3,"h":"h17","drama":0.9}, so call_highlight resolves to an exact tick and the client mirror matches the gateway's numbering and Bot skip.
- Alternatively, emit a {"t":"highlight",id,tick,beat,kind,actors,drama} message.

W6:
- EditMode tests that feed /replay fixtures and assert exact shot lists, including a reload mid-burst.

Mobile/Core:
- None.
