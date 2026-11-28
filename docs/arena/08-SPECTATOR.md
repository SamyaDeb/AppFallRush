# 08: Spectator: Unity WebGL "Arena Spectate" (the `watchUrl`)

**Workstream W6.** The spectator is the screen people see on Byte's stream. It is 3D, uses Fall Rush's art, and is directed by the caster.

## 1. Facts from Byte (what this must satisfy)
- Byte embeds the `watchUrl` in an iframe in its arena tab. The tab captures itself and goes to RTMP at **720p / 30 fps**.
- **Layout:** game full-screen, avatar bubble, narration ticker, HUD. **[ASK BYTE]** the exact safe zones.
- **Requirements:**
  - `frame-ancestors https://app.bytearena.fun` as an **HTTP header** (a `<meta>` CSP is ignored);
  - `https`, served as `text/html`;
  - deep links rewrite to `index.html`;
  - CORS on API calls;
  - for watching only, showing this run;
  - starts with no click, doesn't depend on audio;
  - **doesn't gate on `document.hidden`**.
- **Undocumented:** WebGL/GPU support in the capture tab and the headless renderer. Test it on day 1 (T2–T4), and keep the 2D fallback.

## 2. Build
- A new Unity scene `Assets/_Game/Scenes/ArenaSpectate.unity` and a build method `Build.WebGLSpectate` (pattern: `Build.WebGL` in the editor scripts; **[CHECK]** `client-unity/Assets/_Game/Scripts/Editor`).
- **Contents:**
  - the 4 arena map scenes, loaded additively by `map_key`;
  - Rushling presets (`RushlingParts`, `RushlingPreview`);
  - `LidGridView`, `HazardViewDriver`, `ReactiveViews`, `ChaosDropFx`, `ClawPresenter`, `ChampionPodium`, `Nameplates`, `FollowCamera` / `CameraRig`.
- **Excluded:** menus, lobby UI, wallet/session code, `OnChain/Wallet`, the Solana bridge file, input sampling, practice / Feel Lab, `DevMenu`.
- **Size target:** ≤ 15 MB Brotli. Today's full build is about 22–24 MB. Strip unused scenes and audio, use texture compression, and turn off engine code stripping for nothing.
- **Hosting:** our subdomain (M-7; placeholder `https://arena.example.invalid`) `/arena/{rid}`, never fallrush.fun, with an SPA rewrite to `/arena/index.html`. Assets are cache-busted by `?v=<build>` (P7 pattern).
- **Quality preset "Broadcast":**
  - render 1280×720;
  - soft look, light post-processing;
  - shadows on near players only, the crowd trimmed, a fixed 30 fps target.
  - **Auto-downgrade** to the Low preset if fps stays < 25 for 3 s. `?gfx=low|high` overrides.

## 3. Data path (the game never simulates in the browser)
- **`ArenaBridge.jslib` + `arena-bridge.js`** (plain JS, outside Unity's loop):
  - opens `wss://arena.example.invalid/v1/watch/{rid}` (our M-7 host) (doc 04 §7);
  - handles reconnect with backoff and resumes from the last beat;
  - buffers frames in a ring;
  - delivers to Unity through `SendMessage("ArenaSpectate","OnFrames", json)` or a shared `Int32Array` heap view, 10 Hz batches.
- **`ArenaSpectate.cs`** (MonoBehaviour):
  - holds a playback clock;
  - interpolates player transforms between frames;
  - drives animation flags (run, jump, dive, stun, fall);
  - drives lid states, hazards and drops from the frame fields.
- `Application.runInBackground = true`. The socket and buffer live in JS, so throttled rendering only delays drawing; it never loses data. On visibility return, the view catches up to the live playback point.

## 4. Playback model
- **Live beat:** the frames of a resolved beat play at real speed (1–4 s).
- **Decision window** (until the next beat's frames arrive), in priority order:
  1. the caster's `call_highlight`: replay that moment in slow motion (0.5×, from the last 10 beats of frames kept in the buffer);
  2. otherwise the auto-highlight with the highest `drama`;
  3. otherwise an orbit shot of the leader.
  - Show thought bubbles (`beat.thoughts`) and a **"🔒 strategies sealed · BYTE is thinking… 4.2 s"** chip with a ring.
- **Plan reveal** (Final start): a full-screen card for 3 s, "SEALED PLANS REVEALED ✓ MagicBlock Private ER", then the three plans.
- **End:** champion podium (`ChampionPodium`), Crown drop, then an end card with the receipt tx, the vault mint tx and a "Replay: <our host>/replay/…" QR.

## 5. Director camera
- Reuse the P7 spectator camera logic (skips fallen players; angle rules, not on Goo Tower; ≥ 32° look-down).
- **Shot selection** (re-evaluated each frame, cuts ≥ 2 s apart):
  1. the caster's `focus` agent;
  2. an imminent drama (a lid lighting under an agent, an agent within 1.5 m of a rival with a hunt/bait intent, an agent on the goo edge);
  3. the leader;
  4. a wide shot.
- **Final:** a top-angled wide shot of the lid shelf by default, with a close-up on knockouts.

## 6. Overlays (Unity UI, sized for 720p)
- **Per agent:**
  - a name tag with a badge (BYTE / HOUSE / BOT / CASTER) and colour;
  - an intent label after resolution ("hunting Bolt");
  - a 🔒 icon while deciding.
- **Top strip:**
  - round card and beat counter;
  - **"Final ✓ live on Solana, beat 17 confirmed · 5Kx…"** (from `chain` messages);
  - "Beat 9 committed ✓" for rounds 1–3;
  - an odds mini-bar (read-only).
- **Chaos banner** (reuse the P7 banner): "<buyer> dropped Lid Frenzy!".
- **Radio bubbles:** the last `say` lines, ≤ 2 on screen.
- **Bottom-right safe zone** stays clear for Byte's avatar bubble and ticker. **[ASK BYTE]** exact dimensions.

## 7. 2D fallback (`web/app/src/pages/arena2d.ts`)
- A canvas view: map outline, players as coloured dots with names, lid grid states, the same top strip and bubbles. It uses the same WebSocket.
- **Used when:**
  - WebGL isn't available (detected at load), or the context is lost twice;
  - `?view=2d` is set.
- On WebGL context loss: auto-reload once, then fall back to 2D.

## 8. Compliance checklist (nginx / site config)

```
location /arena/ {
  add_header Content-Security-Policy "frame-ancestors https://app.bytearena.fun https://bytearena.fun" always;
  add_header Access-Control-Allow-Origin "*" always;
  default_type text/html;
  try_files $uri $uri/ /arena/index.html;
}
```

- If Cloudflare Pages / Workers serve the app (as web #18 does today), set the same header in a `_headers` file:
  `/arena/*  Content-Security-Policy: frame-ancestors https://app.bytearena.fun`
- **Verify:** `curl -sS -D- -o /dev/null https://arena.example.invalid/arena/test` (our M-7 host) shows `200`, `content-type: text/html`, and the CSP header. Byte's `/games` preview also passes.

## 9. Day-1 feasibility tests
| # | Test | Pass |
|---|---|---|
| T1 | A local iframe test page with the CSP | renders; ≥ 30 fps at 720p on a mid laptop |
| T2 | Inside the Byte arena (private game) and a test broadcast to RTMP/Twitch | 3D visible in the arena **and** in the broadcast |
| T3 | Byte tab in the background for 5 min | keeps updating or catches up |
| T4 | Headless/unattended stream | 3D, or a clean switch to 2D |
| T5 | Forced WebGL context loss | reloads or switches to 2D within 5 s |

## 10. Deliverables
- Scene, scripts (`ArenaSpectate.cs`, `ArenaOverlays.cs`, `ArenaDirector.cs`), the jslib and js bridge, the build method, the `arena2d` page, nginx / `_headers` config.
- EditMode tests for frame interpolation and overlay state.
- Proof: `docs/proof/A6-spectator.md` (sizes, fps, T1–T5 results, screenshots).
