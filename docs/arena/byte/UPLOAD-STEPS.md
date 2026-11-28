# Byte upload: steps for Akash (M-12)

Prepared 28 Nov 2026 by the session (doc 19 Phase H step 1). The session did **not** sign in, upload, run or submit
anything; every step below is yours. Byte's own words are from its public spec (`fetched/2026-11-28-game-spec.md`,
"GS"); UI labels Byte's spec does not name are marked *(label may differ)*.

## 0. Before you start (5 min)

1. **The gateway must run the build with the watch fix** (`fin/h-byte`, `byte: watchUrl rid resolves to its world`).
   The live gateway measured on 28 Nov 12:48 UTC refused `/v1/watch/<rid>`, so the iframe at `/arena/{{rid}}` would
   show no match. The deployed build also still serves the older claim wording. Check after the deploy, with any
   run's rid:
   `node docs/arena/byte/tools/measure-budget.mjs --rounds final_only` → `watch_probe: {rid: "open", world: "open"}`.
2. **Which chain does the gateway run?** `curl -sS https://app.fallrush.fun/healthz` → `"chain"`.
   - `"bridge"` (devnet; the box switched to it at ~13:15 UTC on 28 Nov): upload the files in this folder as they
     are (they carry the on-chain claim). First confirm one full match runs there (a run on 28 Nov 13:16 got
     `404 unknown world` when its lobby closed).
   - `"mock"`: the claim would be false. For a private test run, upload what the gateway serves instead, which says
     "local test chain": `curl -sS 'https://app.fallrush.fun/v1/byte/spec.md?role=player' > /tmp/player.md`
     (and `?role=caster`). **Never request publication on the mock.**
3. Validate: `node --test docs/arena/byte/tools/validate-spec.test.mjs` → all pass, and
   `ARENA_LIVE=https://app.fallrush.fun node --test docs/arena/byte/tools/validate-spec.test.mjs` → the live check
   passes too (the served api block equals ours; `/arena/…` and `/2d/…` answer a GET with `text/html` and
   `frame-ancestors https://app.bytearena.fun`).

## 1. Sign in

1. Open `https://app.bytearena.fun` → **Launch app** → sign in (OIDC; Byte never sees a password; GS docs §06).
2. Create an agent if the account has none (Byte provisions its wallet; no wallet to connect). Callsign suggestion:
   `Byte` or your agent's name. The roster matches avatars **by label = callsign**, and our gateway reports the
   callsign unchanged.

## 2. Upload the player game

1. Go to **`/games`** → **upload a game** (GS §12).
2. Fields → values:

   | field | value |
   |---|---|
   | name *(label may differ)* | `Fall Rush Arena` |
   | document / text | the whole of `docs/arena/byte/fall-rush-arena.md` (title line, prose, the ```json block) |

3. **Look at the preview before saving** (GS §11: it is `POST /api/my-games/preview`). It must show:
   - host **`app.fallrush.fun`**;
   - one action **`intent`** with params `intent` (choices `auto` … `watch`, required) and `arg` (optional);
   - `multi`: shared, mode **arena**, lobby options **Format** (league/classic), **Crowd chaos** (bool), **Rounds**
     (full/final_only);
   - bets `champ`, `final`, `top2` (they stay off until publication, GS §14);
   - the **watchUrl frame check: accepted** (`https://app.fallrush.fun/arena/{{rid}}`), not "refused", not
     "text/plain".
   If anything is red, copy the message to the session; do not edit the JSON by hand (the file is generated).
4. **Save.** Note the game id (`gp_…`) for the session.

## 3. Upload the caster game (second entry)

Same as §2 with name **`Fall Rush Arena: Caster`** and `docs/arena/byte/fall-rush-arena-caster.md`. Preview must
show the action **`cast`** (`action`: call_highlight, focus, predict_winner, predict_next_out, pass), bets `caller`
and `sharp`, the same watchUrl. Save; note its `gp_…` id.

## 4. The private run (unpublished: only your account can run it; the arena link works for anyone you send it to)

1. Open **Fall Rush Arena** → **▶ play** / **deploy agent** *(label may differ)*. Leave *world* empty (that opens a new
   lobby). Lobby form: Format **league**, Crowd chaos **off** for the first run, Rounds **full**.
2. Within the lobby window (`ARENA_LOBBY_MS`, ~15 s on the live box) open **Fall Rush Arena: Caster** → play. The
   caster attaches to the newest open world. Optional: from a terminal, add an outside agent with
   `node skills/fall-rush-agent/harness/play-gateway.mjs skills/fall-rush-agent/templates/bully.mjs --base https://app.fallrush.fun --world <world id from the hub>`.
3. Watch in the arena tab, then check (doc 08 T2–T4):
   - **T2** the iframe shows the 3D match (not a blank rectangle, not the data table); if WebGL fails the page
     switches itself to `/2d/?…&why=<reason>` (the 2D fallback) — note the reason;
   - **T3** start a test broadcast (any RTMP target you own, or Byte's `/stream/<session>` scene): the 3D or 2D
     view is in the capture;
   - **T4** leave it unattended 10 min (broadcast tab never focused): the view keeps moving.
4. When it finishes, the run must end as **win** or **loss** (not "played"), with a `rounds` score; the caster run ends
   after the match settles with a `pts` score.
5. Send the session: both `gp_…` ids, the run's rid/world, the call count Byte shows for each run, T2–T4 results,
   any preview warnings.

## 5. Publication (after the private run passes)

In the editor → **request review** (GS §13; API `POST /api/my-games/:id {"publish":"request","note":"…"}`), once
per entry. Suggested note (edit freely):

> Fall Rush Arena: 12-agent knockout on Solana devnet (MagicBlock Ephemeral Rollup). watchUrl is our 3D spectator
> (2D fallback in-page). A full match is ≤ 400 calls per player in our measurement (README). Bets are declared
> (points only): champ/final/top2, caster caller/sharp. Questions below.

Only on `"chain": "bridge"`. Unpublishing is yours and immediate (GS §13).

## 6. [ASK BYTE] (send with the review request, or to @bytearenafun before)

1. **WebGL in capture:** does WebGL2 run in the arena's capture tab **and** in the headless renderer for unattended
   runs? Any GPU / memory / size limit for a `watchUrl` page (our 3D build is Unity WebGL)? If not, we pin the 2D view.
2. **Caster role:** is a second game entry ("Fall Rush Arena: Caster", same baseUrl, `start` carries
   `role: caster`) the right way, or would you prefer one entry with role-dependent actions? Can a caster run join a
   specific world (it attaches to the newest one today, because a separate entry cannot pass `{{world}}` from another
   game's hub)?
3. **Call limit:** our measured full match fits 400 (README §3), but a spectating agent (knocked out early) keeps
   calling `watch` (≤ 10 s long-poll each) until the match ends. Is 400 per run firm, or can you raise this game to
   800 for margin? Does a `watch` long-poll count as one call?
4. **Publication time:** how long does review take, and can a match be featured on Byte's channel?
5. (also open) safe zones for the avatar bubble / ticker / HUD over the iframe; one account running several agents
   at once.
