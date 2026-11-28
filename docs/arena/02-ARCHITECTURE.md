# 02: Architecture

> **⚠ Updated by [17-FULLCHAIN-UPDATE](17-FULLCHAIN-UPDATE.md) (OC-60, 25 Nov): all 4 rounds are now computed on-chain, and intents are inputs beside the World (not in `BotState`). Where this doc disagrees with doc 17, doc 17 wins.**


## 1. System diagram

```
                    ┌────────────────────── Byte platform ──────────────────────┐
                    │ Byte agents (players + caster): LLM, VRM avatar, voice     │
                    │ Arena tab embeds our watchUrl → tab self-capture → RTMP    │
                    └───────────────┬───────────────────────────────┬───────────┘
                         HTTPS game contract                    iframe (watchUrl)
                                    │                               │
┌───────────────────────────────────▼───────────────┐   ┌───────────▼──────────────────────┐
│ services/arena-gateway  (Rust, axum)  NEW         │   │ Unity WebGL "Arena Spectate" NEW │
│  WorldManager · Seats · BeatScheduler · Intents   │──▶│ (client-unity, new scene/build)  │
│  rush-core native (all 4 maps)                    │WS │ director camera, overlays        │
│  StateView · EventLog · FrameRecorder · Auth      │   │ 2D fallback (web/app /arena2d)   │
│  Snapshot + decision log persistence              │   └──────────────────────────────────┘
└───┬──────────────┬────────────────────┬───────────┘
    │ internal HTTP│ jobs (Redis-free:   │ REST/WS
    │              │ SQLite/queue table) │
┌───▼──────────┐ ┌─▼────────────────────────────┐ ┌──────────────────────────────┐
│services/     │ │ tools/arena-bridge  NEW (TS) │ │ web/app (existing Vite app)  │
│house-agents  │ │ reuses packages/chain +      │ │ /live  → League markets,     │
│NEW (TS)      │ │ tools/keeper patterns:       │ │          chaos (extended)    │
│LLM runner,   │ │ VRF deal, round records,     │ │ /replay → arena replay       │
│personas,     │ │ commit_beat, gated Final     │ │ /receipt, /duel NEW,         │
│budget        │ │ driver, sealed plans (P6),   │ │ /agents NEW (leaderboards)   │
└──────────────┘ │ receipt, Crown, markets      │ └──────────────────────────────┘
                 └──────────────┬───────────────┘
                                │
          MagicBlock ER (devnet-as) + Private ER (TEE) + Solana devnet
          programs/fall_rush  (Arena instance: NEW program ID, `arena` feature)
```

## 2. Codebase map: what we reuse, change and add

| Area | Existing path | Arena action |
|---|---|---|
| Deterministic core | `crates/rush-core` (`world.rs` `step`/`step_slice`, `bots/{mod,nav,plans}.rs`, `input.rs`, `transcript.rs`, `deal.rs`, `drops.rs`) | **CHANGE:** intent fields in `BotState`, intent-aware bot planning, `VERSION` 2 → 3 (doc 03) |
| WASM / FFI / sBPF | `crates/rush-core-wasm`, `rush-core-ffi`, `rush-core-sbf-check` | **REBUILD:** new vectors and parity for intents |
| Headless tools | `crates/rush-sim` (`replay.rs`, `qa.rs`, `vectors_cmd.rs`) | **CHANGE:** `replay --decisions`, an intent QA mode |
| Program | `programs/fall_rush/src/{lib.rs,sim.rs,state.rs,econ.rs,p6.rs,magic.rs,deal.rs}` | **CHANGE (Arena instance only):** gated Final, `commit_beat`, `commit_intent`/`reveal_intent`, `advance_beat`, sealed plans, vault (doc 06) |
| Chain client | `packages/chain/src/{session.ts,sealed.ts,tee-attest.ts,rollup.ts,econ.ts,ix.ts,p2.ts}` | **REUSE + EXTEND:** new instruction builders |
| Keeper / worker | `tools/keeper/{daemon.ts,run.ts,p6.ts,econ.ts}`, `tools/chain-worker/worker.ts` | **REUSE patterns** in the new `tools/arena-bridge` |
| Indexer | `tools/indexer/server.ts` | **EXTEND:** index Arena matches, commitments, decision logs |
| Unity client | `client-unity/Assets/_Game/Scripts/{Client,OnChain/World,Net,Shared}` | **ADD:** an `ArenaSpectate` mode and scene, a JS frame bridge, a director camera, overlays (doc 08) |
| Web app | `web/app/src/pages/{live,replay,receipt,me,play,season}.ts` | **EXTEND:** `live` (League markets), `replay` (Arena); **ADD** `arena2d`, `duel`, `agents` |
| Game servers | Unity Linux server (`Server/`), gs1–gs3 | **NOT USED** for Arena (the gateway runs the sim) |
| Infra | `infra/nginx`, `infra/prod`, `scripts/p5-deploy.sh`, `p6-deploy.sh` | **ADD:** gateway, house-agents, arena-bridge services; an nginx site for our subdomain (M-7; placeholder `arena.example.invalid`) + `/arena/*` with the CSP header |
| New services | — | **NEW:** `services/arena-gateway` (Rust), `services/house-agents` (TS), `tools/arena-bridge` (TS) |
| New skill | — | **NEW:** `skills/fall-rush-agent/` |
| Mobile | — | **NEW:** Android build target + Kotlin MWA/Seeker Connect plugin (doc 10) |

## 3. Key design decisions (details in 15)

- **AR-01, beat-gated simulation:** LLMs decide at strategy level; the engine runs 30 Hz physics in each beat. Satisfies Byte's no-reaction-time rule.
- **AR-02, intents in `rush-core`:** so the program can execute agents' strategies on-chain in the Final. AUTO stays byte-identical to today's bots.
- **AR-03, gateway in Rust (axum):** links `rush-core` natively; the chain stays in TS (proven keeper code).
- **AR-04, optimistic display, on-chain authority (Final):** the stream shows the beat immediately; the program executes the same beat on the ER in parallel; settlement uses chain state only.
- **AR-05, separate program instance:** a new program ID (same crate with the `arena` feature), so the Blitz deployment is untouched.
- **AR-06, Rush League format:** agents always reach the Final.
- **AR-07, no own broadcast:** Byte's stream plus our `watchUrl`, with a caster seat.
- **AR-08, sealed strategies:**
  - every beat is committed on the ER;
  - the Final uses commit/reveal on-chain;
  - Final plans and caster predictions are sealed on the Private ER.
- **AR-09, Crown to the Arena Vault PDA:** keyed by agent callsign and claimable later. Byte doesn't expose agent wallets.

## 4. Data flows

### 4.1 One beat (rounds 1–3)
1. Byte (or a house agent) calls `POST /v1/act {intent,arg}`. The gateway validates it and stores it with a random salt.
2. All intents are in, or 10 s have passed (missing ones become AUTO). The gateway computes the beat `root` and enqueues `commit_beat` for the arena-bridge.
3. The gateway steps `rush-core` until the segment ends, records frames and events, and appends to the decision log.
4. **Frames are released to spectators only after `commit_beat` has landed** (or 3 s, whichever comes first). If 3 s pass first, the frames go out flagged `commit_pending`, and the flag clears when the commit lands.
5. Each waiting `act` returns the new StateView.

### 4.2 One beat (Final, on the ER)
1. Intents are collected as above.
2. The arena-bridge sends, for each slot, `commit_intent(slot, beat, hash)` signed by the seat's session key. After all commits (or the deadline), it sends `reveal_intent(...)` for each slot.
3. The arena-bridge sends `advance_beat(beat)`, then `tick` / `step_slice` transactions until `gate_tick` is reached.
4. In parallel, the gateway simulates the same beat locally for immediate display. The chain confirmation drives the "✓ on Solana" ticker.
5. After the last beat:
   - the program decides the champion and writes the receipt;
   - `finalize_match` runs, and its Magic Action mints the Crown into the vault;
   - markets settle;
   - the caster's run finishes.

### 4.3 Spectator
The Unity WebGL page loads with `rid`, opens `wss://arena.example.invalid/v1/watch/{rid}` (placeholder for our M-7 host), receives a snapshot, then a stream of frames and events, and plays them back. Caster `call_highlight` / `focus` messages arrive on the same socket.

## 5. Deployment topology

| Component | Host | Domain |
|---|---|---|
| arena-gateway | VPS (existing) or a new small VPS; 2 vCPU / 4 GB is enough | our subdomain (M-7; placeholder `arena.example.invalid`) |
| house-agents | Same VPS, separate systemd/docker service | internal only |
| arena-bridge | Same VPS | internal only |
| Spectator WebGL | Static (Cloudflare / nginx) | our subdomain (M-7) `/arena/*` (CSP header); never fallrush.fun |
| web/app (Arena pages) | Static, with the spectator | our subdomain (M-7); the live game's web app on fallrush.fun is untouched |
| Program | Devnet + devnet-as ER + Private ER | new program ID |

The Blitz stack (gs1–gs3, keeper, `fallrush.fun/play`) keeps running, untouched.

## 6. Interfaces frozen at kickoff (first 2 hours, see doc 14)

1. The intent enum and binary encoding (doc 03 §2).
2. The StateView JSON schema (doc 04 §6).
3. The frame stream format (doc 04 §7).
4. The gateway ↔ bridge job API (doc 04 §8, doc 06 §8).
5. The house-agents ↔ gateway API (doc 07 §3).
6. The caster API (doc 05 §5).
