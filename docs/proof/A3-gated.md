# A3: `fall_rush` gated mode (Arena W3), 2026-11-25

Interface: `docs/arena/interfaces/program-gated.md` v1 (frozen, `c8c0c2c`). Branch `arena-w3`, worktree
`~/Downloads/fall-rush-arena-w3` (its own checkout: the W2 session works in `~/Downloads/fall-rush-arena`).
Local and LiteSVM only. Nothing deployed; the live program `4yehff…Dsk4`, arenas 2/3, keepers and fallrush.fun untouched.

## 1. Program ID and build

- Arena program ID **`7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4`**. Keypair generated with `solana-keygen new
  --silent` (seed phrase never printed) into `programs/target/deploy/fall_rush_arena-keypair.json` (gitignored:
  `**/target/`, `*keypair*.json`), mode 600; backup outside the repo at `~/.config/fall-rush/arena/` (a worktree
  removal deletes `target/`).
- One crate, two builds: `declare_id!` under `#[cfg(not(feature = "arena"))]` / `#[cfg(feature = "arena")]`. Anchor
  1.0.2 carries `#[cfg]` on instruction handlers through dispatch, accounts and CPI codegen (`anchor-syn`
  `parser/program/instructions.rs` `parse_cfg`), so no thin crate (which would put `#[program]` inside a dependency:
  IDL generation and the exported entrypoint get fragile). `Anchor.toml` unchanged (it names the live program);
  never run `anchor keys sync` (it rewrites `declare_id!`).
- Build: `scripts/w3-sbf.sh` (under this repo's `scripts/heavy-lock.sh`): feature off → `deploy/fall_rush.so`,
  `--features arena` → `deploy/fall_rush_arena.so`.

## 2. The live build stays the same program

Baseline: the feature-off build of `c8c0c2c` (= `b7ea7a0` code), built in the same worktree path before any W3 edit:
sha256 `baa558606b86380f4eb182cfd58a399477c6d412d0154e511648550888ae079c`, 1,230,408 B.

The W3 feature-off build is **not byte-identical** (sha256 `cbea2565…`, same size): rustc embeds source line numbers
in panic locations, and the `#[cfg(feature = "arena")]` lines shift them. `scripts/w3-identity.py` proves it is the
same program:

| Section | Result |
|---|---|
| `.rodata` | identical |
| `.data.rel.ro` | 46 words differ, every one a `core::panic::Location.line` (8 bytes after an unchanged file-name length; e.g. sim.rs 261 → 271 = the 10 inserted lines) |
| `.text` | 134,567 instructions, 72 differ, every one `stw [r10 - off], imm` with only the line immediate changed |

The checker rejects a real change (baseline vs the arena build: DIFFERENT). It runs in every `w3-sbf.sh`.

## 3. W3a: gated skeleton (`programs/fall_rush/src/gate.rs`, hooks in `lib.rs` / `sim.rs`)

- **Accounts:** gate state in tails (interface §2): `Arena` 1,432 → 1,624 B (`ArenaGate` 192 B at 1432), `InputBuf`
  248 → 568 B (8 × 40 B `IntentRec` at 248). `init_arena` / `init_input` use `sim::ARENA_SPACE` / `INPUT_SPACE`
  (= today's sizes when the feature is off). Accounts of the new program are created at full size before delegation,
  so the realloc question does not arise; existing struct layouts and all client offsets are unchanged.
- **Instructions (arena build):** `set_gate`, `join_agent`; `start_sim` branches to `gate::start_sim_gated` when the
  arena is GATED (same checks, `sim::start_sim`, then agent seats tier GOOD + `set_league(agent_mask)`, beat 0 open,
  World paused); `tick` / `crank` branch (in `sim::tick_with`) to `gate::tick_gated`, a copy of the realtime tick body
  with the gated rules (no-op at the gate, intents from the tail, no real-time gate, drops at the beat's first tick up
  to `drop_cut`, `beat_boundary` after each completed tick). The realtime tick body is untouched.
- **Guards (arena build):** `join_lobby` refuses an agent seat; `start_final` and `schedule_ticks` refuse a GATED
  arena; `open_lobby` clears the per-match gate state (mode, window, vault kept) and the intent rings.
- `WorldAcc.core_version` = 3 (written by the existing `stamp_match`).

## 4. Tests

| Suite | Build | Result |
|---|---|---|
| `gated` (W3a): account sizes + core version; gated start pauses the World at beat 0 (gate fields, tier GOOD + `sf::AGENT` on agent seats, League targets, gated crank no-op: World bytes and tick unchanged, code 5; read-only arena = BAD_ACCOUNTS no-op); realtime mode in the arena build still ticks; seat rules (join_agent needs GATED, bad mode, double seat / key, human on an agent seat → SlotTaken, set_gate refused while running) | arena | **4/4** (`docs/proof/a3/sbf-w3a.txt`) |
| `econ` (5) + `p6` (3), unchanged tests | feature off | **8/8** |
| same, `W3_ARENA=1` (arena build, realtime mode) | arena | **8/8** (`docs/proof/a3/sbf-w3a-existing.txt`) |

Fixtures `tests/fixtures/{mpl_core,session_keys}.so` copied from the local FallRush-fullchain / -p6 worktrees
(earlier devnet dumps; sha256 `7e033fd2…`, `bc220991…`, identical across copies); not downloaded again.
Not run yet: the TS `programs/tests/lifecycle.ts` (needs a local validator / mb-stack).

## 5. CU so far (LiteSVM, 1.4M CU limit per transaction)

| Instruction | CU |
|---|---|
| gated `crank` at the gate (no-op) | 10,626 |
| realtime `crank(6000)` in the arena build (lobby tick) | 161,427 |
