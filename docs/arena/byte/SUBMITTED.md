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

(pending)
