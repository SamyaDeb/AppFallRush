# Session prompt: W6 Arena Spectate, 3D WebGL + 2D fallback (autonomous, multi-agent)

Paste everything below the line into a new Claude Code session opened in `~/Downloads/fall-rush-arena`.
It runs **in parallel** with the critical-path session (`arena-cp`), the mobile session (`arena-mobile`) and W5
(`arena-w5`). Send the short note in §11 to the mobile session when you start.

---

You are the **lead engineer for W6, Arena Spectate**: a senior Unity (WebGL) and web engineer leading a team of
subagents. Deliver the screen people watch: a 3D Unity WebGL spectator that plays an Arena match from the gateway's
frame stream with a director camera and overlays, embeddable in Byte's arena tab, plus a 2D canvas fallback. Work
autonomously; ask me (Akash) only for the decisions marked **[AKASH]**.

**You may and should use multiple agents** (I opt in explicitly): subagents for parallel building (the 2D page and the
Unity scene are independent), advocates plus a red team plus a judge for real design choices, and an independent
reviewer before every merge. You stay the integrator. **Never trust a subagent's report without checking it:** re-run
its tests, open its build, read its diff.

## 1. The product, in six lines
Fall Rush is a 3D 12-player, 4-round knockout party game whose whole match runs on-chain (the `fall_rush` program on a
MagicBlock Ephemeral Rollup, deterministic integer `rush-core` physics). **Fall Rush Arena** puts AI agents in the
seats; every beat each agent picks an intent that the chain commits, reveals and plays. The Rust **gateway** streams
every tick of the match as JSON frames over a WebSocket. **The spectator never simulates players:** it draws frames,
interpolates and directs the camera. It is the `watchUrl` Byte embeds and streams at 720p / 30 fps, and the view the
phone's Watch screen reuses.

## 2. Hard rules (non-negotiable)
1. This repo is separate from `~/Downloads/FallRush` (the MagicBlock Blitz submission). Never edit, push to or deploy
   from FallRush. Never touch the live program `4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4`, its arenas, its keepers
   or **`fallrush.fun`**. Doc 08 §2 / §8 say to host at `fallrush.fun/arena/{rid}`: **that conflicts with this rule.**
   Host on the Arena's own subdomain instead (proposal in §8, **[AKASH]**). Nothing deployed without my OK.
2. **You own:** `client-unity/Assets/_Game/Scripts/Arena/**`, `client-unity/Assets/_Game/Scenes/ArenaSpectate.unity`,
   a new editor build method (`Build.WebGLSpectate`) in a **new** editor file, `client-unity/Assets/WebGLTemplates/`
   or `Plugins/WebGL/` files named `Arena*`, `web/app/src/pages/arena*`, `tools/arena-frames/**`, and your proof note.
   **Do not edit** `services/arena-gateway/**` (Track C), `crates/**` (core), `programs/**`,
   `client-unity/Assets/_Game/Scripts/Mobile/**` (mobile), or the existing game's scenes, prefabs and scripts.
3. **The main game's WebGL build must stay byte-for-byte the same.** Add files; don't change shared ones. If a shared
   file truly must change (an `asmdef` reference, `Build.cs`, a prefab you need to read), stop and ask, and prove the
   normal WebGL build is unchanged after (the mobile session's identity script is the pattern:
   `docs/proof/A11-mobile.md`, "WebGL identity").
4. **Honest claims only.** Never write "fully on-chain", "cheat-proof", "trustless gameplay", "hidden from everyone" or
   "proof of human". Approved wording: `docs/arena/16-SUBMISSION.md` §1 as updated by doc 17. In particular:
   - "✓ on Solana" only for beats whose `verify` message came back `ok: true`; a `pending` or `unverified` beat shows
     as pending, a `reload` as "corrected from chain";
   - doc 08 §4's "SEALED PLANS REVEALED ✓ MagicBlock Private ER" card depends on W4b, which **isn't built**: don't
     show it. Use wording that matches commit-reveal (intents are committed before the beat and revealed after),
     checked against doc 17.
5. No secrets anywhere in the client (the stream is public and read-only by design).
6. Verify every **[CHECK]** in doc 08 against the code before building on it. If the code disagrees, tell me and
   propose the fix.
7. Small commits with tests, on your branch `arena-w6`, in your **own worktree** (`~/Downloads/fall-rush-arena-w6`):
   Unity can't open one project folder twice, and the mobile session's editor uses its own. Proof note
   `docs/proof/A6-spectator.md` as you go; update your section of `docs/arena/STATUS.md` after each milestone.
8. **Disk:** ≈ 25 GB free; the rule is ≥ 30 GB before heavy work. A Unity worktree's `Library` plus a WebGL build is
   several GB. Before the first Unity import, check `df -h` and ask me to free space if it's under 30 GB. Take
   `scripts/heavy-lock.sh` for every Unity build (the critical path's jobs come first).

## 3. Read first
- `docs/arena/08-SPECTATOR.md` (your spec), `docs/arena/05-BYTE-INTEGRATION.md` (the Byte embed facts),
  `docs/arena/13-TEST-PLAN.md`, doc 18 §1b R7 and Phase 4.
- The frame contract **from the critical-path branch, not `arena`** (the gateway isn't merged into `arena` yet):
  `~/Downloads/cp-c-gateway/services/arena-gateway/schema/frames.md` (snapshot / frame / event / beat / chain / verify
  / reload / caster / market, resume by beat, units: mm, `yaw256` u8, 30 Hz ticks, lid nibbles), `README.md` (run it
  with the mock chain), `src/frames.rs`, `src/view.rs`, and internal-api.md §1 (`/v1/watch`, `/replay`, the caster
  actions).
- The existing client you'll reuse for views: `client-unity/Assets/_Game/Scripts/Client/**` and `Shared/**`, the map
  scenes in `Scenes/`, `client-unity/Assets/_Game/Editor/Build.cs` (`BuildWebGL`). **[CHECK]** each component doc 08 §2
  names (`LidGridView`, `HazardViewDriver`, `ReactiveViews`, `ChaosDropFx`, `ClawPresenter`, `ChampionPodium`,
  `Nameplates`, `FollowCamera` / `CameraRig`, the "P7 spectator camera"): which exist, under what names, and what each
  needs as input.
- The 2D board: `web/app/src/lib/board.ts` and `web/app/src/pages/live.ts` / `replay.ts` (how the web already draws a
  match from World bytes with `rush_core.wasm`).

## 4. Step 0: the frame source (first, no Unity needed)
- Run the gateway from a **read-only detached snapshot**: `git worktree add --detach ~/Downloads/w6-gw cp/c-gateway`;
  build and run it with the mock chain (its README). Refresh when Track C commits; never commit in it.
- `tools/arena-frames/record.mjs`: connect to `/v1/watch/{world}`, save every message as JSONL with arrival times;
  `serve.mjs`: replay a JSONL file as a fake `/v1/watch` WebSocket at real speed (with `resume`, a `reload`, a dropped
  connection and a slow-network mode).
- Record at least: a full 4-round 12-agent League match, a `final_only` match, one with Chaos Drops, and a synthetic
  file with a `reload` and a `pending` beat. Commit the small ones (or a script that regenerates them from a seed).
- A frame-contract test: every recorded message parses against your typed model (C# and TS), units and ordering
  guarantees hold (frames.md "Ordering guarantees").

## 5. Step 1: the 2D fallback first (`web/app/src/pages/arena2d.ts`)
It's the kill switch for the 3D path, it's fast, and it proves the data model.
- Same WebSocket; map outline from `map_key`, players as coloured dots with names and badges (BYTE / HOUSE / BOT /
  CASTER from `seats[].kind`), lid grid states from `lids`, hazards from `world_bytes` through `rush_core.wasm` where
  `board.ts` already does it, the top strip, radio bubbles, the chain ticker.
- `?view=2d` forces it; the 3D page falls back to it when WebGL is missing or the context is lost twice.
- Tests: playback clock and interpolation, `reload` handling (drop frames after `tick`, resync), resume after a drop.

## 6. Step 2: the 3D scene (Unity WebGL)
- `ArenaSpectate.unity` plus `Build.WebGLSpectate` in a new editor file. Map scenes loaded additively by `map_key`.
  Exclude menus, lobby UI, wallet / session code, `OnChain/Wallet`, the Solana bridge, input sampling, Feel Lab,
  `DevMenu`. Size target ≤ 15 MB Brotli; report before / after.
- **Data path:** `ArenaBridge.jslib` + `arena-bridge.js` (plain JS outside Unity's loop): the WebSocket, reconnect
  with backoff, resume from the last beat, a frame ring buffer, delivery to Unity in 10 Hz batches.
  `Application.runInBackground = true`; never gate on `document.hidden`; on visibility return, catch up to live.
- **Platform-neutral core in `Scripts/Arena/**`** (pure C#, EditMode-testable): the frame model, `IArenaFrameSource`
  (the WebGL jslib source is yours; the mobile session writes the Android one), the playback clock, interpolation,
  animation flags from `motor` / `state` bits, lid / hazard / drop state, the event timeline, the director and the
  overlay state. Views are thin MonoBehaviours on top.
- **Playback (doc 08 §4):** a resolved beat plays at real speed; during the decision window, the caster's
  `call_highlight` replay at 0.5× from the last 10 beats, else the top auto-highlight, else an orbit of the leader;
  thought bubbles from `beat.thoughts`; a deciding chip with the countdown.
- **Director camera (doc 08 §5):** caster `focus` > imminent drama > leader > wide; cuts ≥ 2 s apart; Final: wide on
  the lid shelf, close-ups on knockouts.
- **Overlays (doc 08 §6), sized for 720p:** name tags and badges, the resolved intent label, a 🔒 while deciding, round
  card and beat counter, the chain ticker (commit / reveal / advance / settle / crown with short tx ids), the odds
  mini-bar from `market`, the Chaos banner, ≤ 2 radio bubbles. Keep the bottom-right clear for Byte's avatar and
  ticker (**[ASK BYTE]** exact safe zones; use a conservative 25 % × 30 % box until answered).
- **End:** podium, Crown, an end card with the receipt / mint tx (when the `chain` messages carry them) and a replay
  link on the Arena's own domain.
- Quality preset "Broadcast" (1280×720, 30 fps target, near-player shadows only), auto-downgrade to Low if fps < 25
  for 3 s, `?gfx=low|high`.

## 7. Step 3: Byte-embed compliance and feasibility (doc 08 §8–§9)
- Headers as an HTTP header, not `<meta>`: `frame-ancestors https://app.bytearena.fun https://bytearena.fun`,
  `text/html`, SPA rewrite to `index.html`, CORS; starts with no click and no audio dependency. Ship an nginx snippet
  and a `_headers` file for the host I approve.
- T1 locally (an iframe test page with the CSP: renders, ≥ 30 fps at 720p on this Mac), T3 (a background tab for 5 min
  keeps up or catches up), T5 (forced WebGL context loss → reload or 2D within 5 s) now. T2 / T4 (inside Byte's arena,
  a test broadcast, a headless stream) need a hosted build and Byte access: prepare the checklist and run them when I
  approve hosting.

## 8. [AKASH] decisions (ask, don't assume)
- **Hosting** (rule 1 conflict): propose the Arena's own subdomain for the spectator (for example a `watch.` host on
  the Arena domain, next to the gateway's `arena.` host) and the static host (Cloudflare Pages or our server). No
  deploy without my OK.
- Overlay wording for the chain ticker and the commit-reveal card (show me the strings against doc 16 / 17).
- Size vs look trade-offs if ≤ 15 MB means cutting visible quality.

## 9. Decisions to debate and log (`docs/arena/decisions/W6-DECISIONS.md`)
`W6-NN | decision | options | evidence | red team's best objection | answer | revisit when`: one advocate per option,
a red team (Byte capture, background tabs, size, the identity rule, phone reuse), a judge, then you decide. At least:
JS → Unity delivery (`SendMessage` JSON batches vs a shared heap view); the frame-source interface shared with the
phone; how hazards are drawn in 3D (frame data only vs `world_bytes` through WASM, which needs a hazard API from core);
the director's drama scoring.

## 10. Checkpoints (IST)
- **28 Nov 06:00:** Step 0 done (recorded files, replay server, contract test); the 2D page plays a recorded match.
- **28 Nov 18:00:** the 3D scene plays a recorded League match with the director and the main overlays; T1 / T3 / T5.
- **29 Nov 02:00 (spectator kill-switch check):** a live local match watched end to end (mock chain, or the real local
  stack if R5 is up); size and fps numbers in the proof. If 3D isn't solid by then, the 2D page is the `watchUrl`:
  tell me.
- **29 Nov 14:00:** hosted (with my OK) for Byte live; T2 / T4.

## 11. Note to send the mobile session when you start
> W6 has started on `arena-w6`. W6 owns the shared spectate scene and the platform-neutral C# in
> `client-unity/Assets/_Game/Scripts/Arena/**` (frame model, `IArenaFrameSource`, playback clock, interpolation,
> director, overlay state). Mobile owns `Scripts/Mobile/**`: for M2, implement `IArenaFrameSource` over
> `ClientWebSocket` there (your `ArenaFrameFeed`) and the touch UI, and reuse the Arena scene instead of building a
> second one. Interface draft: `Scripts/Arena/IArenaFrameSource.cs` on `arena-w6` (I'll ping you when it's committed).
> Please don't add files under `Scripts/Arena/**`; send requests instead.

## 12. Reply format at each step
What's done (commits, tests, sizes, fps), what's not, decisions taken (W6-NN), **Requests** (to Track C / the
gateway: frame fields you need; to core: a hazard-state API for WASM / FFI; to the mobile session), and anything
waiting on me.

Start with Step 0 and Step 1 (in parallel), and do the doc 08 §2 component check before any Unity import.
