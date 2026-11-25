# 13: Test plan and quality bars

## 1. Layers

| Layer | Tool | Gate |
|---|---|---|
| rush-core intents | `cargo test`, proptest, golden vectors (`rush-sim vectors --intents`) | **AUTO vectors unchanged**; new vectors native = WASM = sBPF |
| Intent behaviour | `rush-sim qa --intents` (50 runs × intent × map) | each intent's measurable effect; 0 soft-locks |
| CU | LiteSVM (`rush-core-sbf-check`) | Final with 3 intent seats: worst tick ≤ 300k CU |
| Program | program-test + local `mb-stack` + 2 VRF oracles (existing `scripts/m0-test-local.sh` pattern) | commit/reveal, gating, vault, BeatLog, security cases |
| Gateway | `cargo test` + HTTP contract tests | Byte examples pass; tolerance; idempotency; finished-run behaviour |
| House agents | vitest + schema fuzz + injection tests | AUTO on bad output; injection ineffective |
| Spectator | Unity EditMode + T1–T5 (doc 08) | interpolation; overlays; iframe compliance; fallbacks |
| End-to-end (devnet) | `scripts/a-health.sh` + scripted matches | 5/5 full matches settle; display = chain each beat |
| Byte | preview + private runs + published runs | ≥ 10 complete runs; calls ≤ 120 per player |
| Load | 3 worlds × 6 agents, 30 min | no server-caused deadline miss; ER beat p95 ≤ 3 s |
| Chaos | kill gateway / bridge / house-agents; TEE down; LLM down; RPC 429 | documented recovery for each, timings recorded |

## 2. Quality bars (must hold before submission)
- **Agent play:**
  - median agent survives ≥ 2 rounds;
  - no agent eliminated in the first 15 s of round 1 in ≥ 95 % of matches;
  - AUTO rate < 10 %;
  - at least 1 visible "smart" moment per match (bait, hunt, rob that works), caught by the highlight picker.
- **Pacing:** ≥ 40 % of stream time with live motion; mean decision wait ≤ 8 s; never a frozen frame.
- **Chain:**
  - 100 % of Finals settle from on-chain state;
  - the display transcript hash = the on-chain transcript hash for every Final beat;
  - every rounds-1–3 beat has a `BeatLog` commitment, and `/replay` verifies the reveals.
- **Byte:** preview passes; published; bets active; iframe renders in the arena and in a test broadcast.
- **Reliability:** each chaos test recovers without manual on-chain surgery.

## 3. Proof documents (write as you go, like the existing `docs/proof/*`)
- `docs/proof/A1-intents.md`: vectors, QA table, CU table.
- `docs/proof/A2-gateway.md`: contract tests, load, recovery.
- `docs/proof/A3-gated-final.md`: signatures for every instruction type, CU, timings, 5/5 settle.
- `docs/proof/A4-sealed.md`: commitments, plan reveal timings, TEE fallback.
- `docs/proof/A6-spectator.md`: sizes, fps, T1–T5, screenshots.
- `docs/proof/A7-byte.md`: spec, preview, runs, call counts, broadcast test.
- `PROOF.md` (repo root): add an "Arena" section with one explorer link per system.
