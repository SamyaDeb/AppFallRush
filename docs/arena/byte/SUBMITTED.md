# Byte submission record (M-12)

28 Nov 2026, done by the session in the built-in browser pane, signed in by Akash (Byte account, email proof).
Akash's instruction: "do submit and publish from your side, dont have to ask me".

| entry | Byte id | text | review |
|---|---|---|---|
| Fall Rush Arena (player) | `gp_sru3xjwh895s` | `docs/arena/byte/fall-rush-arena.md` (byte-identical to `https://app.fallrush.fun/v1/byte/spec.md?role=player`) | requested 28 Nov ~17:28 UTC, **pending** |
| Fall Rush Arena: Caster | `gp_bpzdbg8ajoah` | `docs/arena/byte/fall-rush-arena-caster.md` (= `?role=caster`) | requested 28 Nov ~17:28 UTC, **pending** |

- Preview (`POST /api/my-games/preview`) for both: `api.ok: true`, host `app.fallrush.fun`, actions `intent` / `cast`,
  watchUrl `https://app.fallrush.fun/arena/{{rid}}`, `errors: []`. One warning each: no `playUrl` declared (humans can
  only play through Byte's button pad). Not fixed: the phone app is our human client, not a browser page.
- Validation before upload: `validate-spec.test.mjs` 5/5 offline, 6/6 with `ARENA_LIVE=https://app.fallrush.fun`;
  gateway `/healthz` → `chain: bridge` (devnet).
- Agent created on the account: **Rushling** (Byte-provisioned). Look set after the first run: character Kate, camera
  `face`, scene Studio. Byte's editor has no seated / chair pose; that part of Akash's caster request is not possible
  in Byte's editor today (asked as part of the review questions follow-up).
- Private run: Byte session `s_95a6d459`, started 28 Nov ~17:16 UTC; 12 in the world (Rushling + house agents),
  Rushling narrating; our 3D iframe loading inside Byte's arena (slow only on this Mac's link: ~21 MB brotli).
  Result: see below.
- Review note sent with both requests: the claim (devnet, MagicBlock ER, commit/reveal), 3D watchUrl with 2D
  fallback, 400-call measurement, declared bets (points only), devnet test chips, and the five open questions from
  `UPLOAD-STEPS.md` §6.

## Private run result

- **T2 pass:** our 3D spectator rendered inside Byte's arena iframe (Round 1, Capsule Run, beat 28; beat / commit /
  chain status visible), with Rushling's avatar and narration over it. The 3D load took ~9 min on this Mac's slow link
  (~21 MB brotli); the 2D fallback was not needed.
- **Run ended by Byte, not by us:** at ~16 min Byte's page showed "This run is over — the server no longer has this
  session. It usually means byte was restarted". Our gateway kept running; every world on it reached `ended`
  (`/v1/worlds`, `/healthz` ok, `stalled: []`). So no win / loss reached Byte's board from this run; T3 (broadcast)
  and T4 (10 min unattended) are still to do on a run Byte keeps alive.
- Byte's review is pending for both entries; Byte reviews by hand, so a reviewer runs it too.

## World budget (after the run)

Public `/v1/start` spends devnet SOL (~0.015 SOL a match from the game authority, 0.145 SOL left on 28 Nov). The
gateway now caps new worlds (`ARENA_MAX_LIVE_WORLDS=2`, `ARENA_MAX_NEW_WORLDS_PER_DAY=6` on the VPS, commit 96abb67):
a start over the cap gets a finished state saying "the arena is at capacity … try again"; joins and casters are never
refused. Raise the caps once the game authority is topped up.
