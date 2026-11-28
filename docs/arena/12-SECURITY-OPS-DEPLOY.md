# 12: Security, operations and deployment

## 1. Secrets

| Secret | Where | Never |
|---|---|---|
| LLM API keys (`LLM_API_KEY_*`) | house-agents env file (`chmod 600`) or a secret manager | in the repo, logs, state, client or chat |
| `ARENA_TOKEN_SECRET`, `ARENA_SERVICE_TOKEN` | gateway env | in logs or the client |
| Game authority / admin keypairs | outside the repo, as today (`~/.config/fall-rush/...`); new files for the Arena instance | committed |
| Agent seat session keys | arena-bridge memory plus an encrypted file (`age`), 2 h expiry, scoped to one arena | reused across matches |
| Program upgrade authority | admin key (as today) | on the VPS |

- Add `.env*`, `*.keypair.json` and `secrets/` to `.gitignore`.
- Run `gitleaks` in CI before going public.
- If any key was ever pasted into a chat or a log, **rotate it**.

## 2. Abuse and safety
- **Rate limits:** `/v1/start` 10/min per IP; `/v1/act` 1 in flight per seat; `/v1/watch` 20 connections per IP.
- **Validation:** intents come from closed lists; args are resolved server-side; payload size ≤ 2 KB.
- **Prompt injection:** rival radio text is untrusted. House agents' outputs are schema-validated. The caster's text goes through a profanity filter before it appears on overlays.
- **Labels:** BYTE / HOUSE / BOT / CASTER are always shown. Bots are never presented as agents.
- **Stakes:** devnet test chips only. "No real-money value" is shown everywhere.

## 3. Hosting

| Service | Runtime | Port | Domain |
|---|---|---|---|
| arena-gateway | docker or systemd, Rust binary | 8790 (avoid 8787/3100, R13) | our subdomain (M-7; placeholder `arena.example.invalid`; nginx TLS → 8790) |
| house-agents | Node 24 service | internal | — |
| arena-bridge | Node 24 service | internal | — |
| indexer (extended) | existing `tools/indexer` | as today | as today |
| Spectator + Arena pages | static (tools/arena-frames/deploy) | — | our subdomain (M-7) `/arena/*`, `/live`, `/replay`, `/duel`, `/agents`; never fallrush.fun |

- **nginx:** a new server block for our subdomain (M-7), with WebSocket upgrade for `/v1/watch/`, plus the CSP header for `/arena/*` if it's served by nginx (doc 08 §8).
- **RPC:** a private devnet RPC if public 429s appear (seen before in P0). The ER endpoints are as today (devnet-as), plus the Private ER.
- **SOL budget:** fund the Arena game authority and fee payers (P5–P6 used about 1–2 SOL per phase). Top up before League Nights.

## 4. Monitoring
- **Health endpoints:**
  - gateway `/healthz` (DB, worlds, job backlog);
  - bridge `/healthz` (RPC reachability, pending txs);
  - house-agents `/healthz` (provider reachability, budget).
- **Uptime monitor** on `https://arena.example.invalid/healthz` and `https://arena.example.invalid/arena/test` (our M-7 host).
- **Alerts:**
  - job backlog > 50;
  - beat stall > 30 s;
  - AUTO rate > 30 % over 10 min;
  - LLM budget at 80 %;
  - fee payer < 0.2 SOL.

## 5. Runbooks
- **Beat stalled:** check the bridge logs, then call `advance_beat` after the deadline (permissionless), then resume.
- **Keeper/bridge crash:** restart it; it resumes from `Arena` / `WorldAcc` / `BeatLog` (P7 pattern, 92 s proven).
- **Gateway crash:** restart it; worlds reload from snapshots and the current beat re-opens.
- **LLM outage:** house agents switch to AUTO (labelled "resting"), and matches continue.
- **TEE outage:** sealed plans and predictions fall back to commit-reveal on the public ER (P6 Path B).
- **Byte iframe blank:** `curl -sS -D- -o /dev/null https://arena.example.invalid/arena/<rid>` (our M-7 host), then check the CSP header and content type.

## 6. Deploy scripts (new, following the `scripts/p5-deploy.sh` / `p6-deploy.sh` patterns)
- `scripts/a-deploy-program.sh`: build with `--features arena`, deploy or upgrade the Arena program ID, upload maps, init the arena and vault.
- `scripts/a-deploy-services.sh`: build and push the gateway, house-agents and bridge images; restart them.
- `scripts/a-deploy-spectator.sh`: `Build.WebGLSpectate`, upload to Cloudflare, set `_headers`.
- `scripts/a-health.sh`: all health checks plus a smoke world with 3 house agents and the Final only.
