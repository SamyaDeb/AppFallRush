# Checklist: Byte track

Source: `docs/arena/16-SUBMISSION.md` §9 and §2. Status as of 2026-11-28. Evidence paths are under the repo root.
Live URL: https://app.fallrush.fun (mock chain until the devnet redeploy).

| Done | Requirement | Evidence | Status / waits on |
|---|---|---|---|
| [ ] | Spec passes Byte preview | `docs/arena/byte/fall-rush-arena.md`, `docs/arena/byte/UPLOAD-STEPS.md` | pending: Byte upload, Akash signs in |
| [ ] | Published; bets active | `docs/arena/byte/UPLOAD-STEPS.md` | pending: Byte upload (Akash) |
| [ ] | >= 10 complete runs (>= 3 full matches, >= 1 with an outside agent), caster runs included | none yet (Phase H) | pending: upload, then runs; do not claim any count |
| [ ] | Iframe renders in the arena plus a test broadcast, or the documented 2D fallback | `docs/proof/A6-spectator.md` §8 (2D), §9 (3D in a Byte-like iframe); commit 41fa6b1 (2D rebuilt, 18/18 beats, 59.9 fps) | partial: 2D done and verified on a live devnet match; 3D spectator fix is running (3D build crashed on the devnet stream) |
| [ ] | Calls per full match measured (<= 120) | `docs/arena/byte/budget-2026-11-28-live.json` | pending: re-measure inside Byte after upload |
| [ ] | Public repo | repo `README.md` (Arena section per doc 16 §7) | pending: push (Akash); never pushed by the build agents |
| [ ] | Byte video (75-90 s, doc 16 §8; script trimmed to ~88 s) | `docs/arena/submission/VIDEO-SCRIPTS.md` (Byte script), `SHOTLIST-SCREEN.md` | pending: Akash films; the lead captures the screen shots |
| [ ] | Devnet evidence for the headline claim ("on Solana devnet" only after this) | `docs/proof/A6-devnet-plan.md` §8; A6 proof file when written | pending: 5 gated devnet matches (proof A6, running) |
| [x] | Headline claim backed on the local MagicBlock stack | `docs/proof/A4-bridge.md` §11, `A3-gated.md` §5, `A7-merge.md` §2, `docs/arena/17-FULLCHAIN-UPDATE.md` | done (local stack; say so) |
| [x] | Agent skill ("Bring your own agent: one skill") | `skills/fall-rush-agent/`, light suite `skill` | done; fresh-agent proof note still missing |
| [x] | House agents with latency and injection numbers; AI caster | `docs/proof/A5-house-agents.md` §10, §12 | done; LLM vs built-in bots quality not concluded, not claimed |
| [x] | Disclosures present in README, deck, video | `docs/arena/16-SUBMISSION.md` §3 | done in doc 16; recheck on final README |
| [x] | No banned phrase in public text | `node scripts/check-claims.mjs` (now also covers `docs/arena/submission/*.md`) | done, runs in light suite `claims` |
| [ ] | Push and submit | none | pending: Akash (nothing is pushed or submitted by the agents) |

## Dev3pack notes cited by doc 16
| Done | Item | Evidence | Status |
|---|---|---|---|
| [ ] | [ASK DEV3PACK] pre-kickoff code provenance answered honestly | `docs/arena/MANUAL-TASKS.md` line 37; README before/during table (doc 16 §7) | pending: Akash asks; README states the split meanwhile |
| [ ] | `hackathon-start...main` diff link | doc 16 §7 | pending: Akash creates the tag |
| [ ] | [ASK BYTE] questions answered | `docs/arena/19-REMAINING-PLAN.md` §11 | pending: Akash |
