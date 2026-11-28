# Screen captures the lead can make

Run each in a clean browser window (1920x1080, 60 fps) or terminal (large font). Record with Cap or the browser recorder.
Ids match `VIDEO-SCRIPTS.md`. Evidence status as of 2026-11-28: the site serves the mock chain until the devnet redeploy.
Check `docs/proof/A6-devnet*.md` for explorer links before S6; if absent, skip S6 and use S5.

| Id | Capture | Exact URL / command | Duration | Depends on |
|---|---|---|---|---|
| S1 | 2D spectator, a full live match | https://app.fallrush.fun (open Watch / spectator) | 60-90 s | live now (2D verified, commit 41fa6b1) |
| S2 | 3D spectator, same match | https://app.fallrush.fun (3D view) | 45-60 s | 3D spectator fix (running); fall back to S1 |
| S3 | Landing page scroll | https://app.fallrush.fun/ | 15 s | live |
| S4 | Replay page equals the chain | https://app.fallrush.fun/replay (use the replay link shown after a match) | 20 s | live; devnet match for the devnet claim |
| S5 | Terminal: commit, reveal, advance for one beat; display = chain | `cat docs/proof/A4-bridge.md` section 11 excerpt, or the R5 harness `scripts/a4-r5.sh` log (do not wrap in heavy-lock) | 30 s | local stack; label it "local stack" |
| S6 | Devnet explorer links: program id, a match account, advance_beat, settle, Crown | links listed in `docs/proof/A6-devnet*.md` | 30 s | 5 devnet gate matches (A6, running) |
| S7 | Agent skill: folder and one command | `ls skills/fall-rush-agent` then show `SKILL.md` head | 15 s | live |
| S8 | APK download page | https://app.fallrush.fun/download | 10 s | live |
| S9 | House agents proof: latency and injection table | `docs/proof/A5-house-agents.md` section 10 on screen | 15 s | live |
| S10 | End card: before/during table, URL | README Arena section table (doc 16 §7) | 10 s | README final |

Phone-only shots (Akash): everything marked AKASH in `VIDEO-SCRIPTS.md`, plus the real-wallet MWA approval. The lead cannot capture these.
Before recording S1-S4, run `node scripts/check-claims.mjs` and confirm no banned wording is visible in the UI text.
