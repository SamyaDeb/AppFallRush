# A6 plan: Arena on devnet (DRAFT — nothing runs without Akash's OK)

**Status:** draft, 2026-11-27 22:10 IST. Final version goes to Akash at the 28 Nov 18:00 checkpoint, after R5 passed
locally and W3c + markets are merged. One OK covers the whole list below; anything outside it is asked again.

## 1. Measured inputs (read-only RPC, 2026-11-27 ~22:00 IST)
| Item | Value | How |
|---|---|---|
| devnet-as slot time | **10.02 ms** (2,067 slots in 20.72 s) | `getSlot` twice, 20 s apart (scratch `slot.mjs`) |
| devnet-as blockhash lifetime | **≈ 60 s**: `lastValidBlockHeight − slot = 6,000`; a fresh blockhash went invalid after **62.8 s** | `isBlockhashValid` polled every 3 s |
| Solana devnet slot time | 250.5 ms (82 slots in 20.5 s) | same |
→ `set_arena(slot_ms = 10)`; decision window 10 s = 1,000 slots; the bridge re-signs only once a blockhash is dead
(≈ 60 s) and refreshes every 64 signatures. Re-measure right before the deploy and record it here.

## 2. Program size
| Build | `.so` | Room under `--max-len 1500000` |
|---|---|---|
| arena v1.2-P | 1,350,976 B | 149,024 B |
| arena v1.2-P + W3c | 1,391,904 B | 108,096 B |
W3c and markets must be in the **first** deploy: a later upgrade needs another ≈ 9.4 SOL buffer (refunded after).
[CHECK at deploy: the size of the final merged build.]

## 3. Wallets (paths only, never keys) — Akash to provide / confirm
| Role | Needs | Balance needed |
|---|---|---|
| Deployer = upgrade authority | pays program data + buffer | ≈ 20 SOL at peak |
| Game authority (= bridge authority) | `initialize_config`, arenas, `join_agent`, aborts | ≈ 2 SOL |
| Bridge fee payers × 2 lanes (crank, decisions) | Solana-side fees only (rollup tx are free) | ≈ 0.5 SOL each |
| Seat master secret (HKDF, CP-03) | 32 random bytes, own 0600 file | 0 (seats hold no SOL) |
Secrets live under `~/.config/fall-rush/arena-devnet/` (outside the repo) or the server's secret store.

## 4. Cost (devnet SOL)
| Item | Locked | Transient |
|---|---|---|
| Program data, `--max-len 1500000` | ≈ 10.44 (refundable: `solana program close`) | buffer ≈ 9.4 during deploy → peak ≈ 19.9 |
| Config | ≈ 0.002 | |
| Per arena: 5 map blobs ≈ 0.99, arena / world / event log / 12 InputBufs ≈ 0.13, DropQueue + 5 Markets [CHECK size] | ≈ 1.2 × 2 arenas (pool N = 2 for the gate; 4 only if needed) | |
| Delegation records | ≈ 0.05 per arena | |
| Per match: `create_match` + VRF deal | ≈ 0.01 | |
| Crown (Core asset rent, to the vault) | ≈ 0.003 per settled match | |
| Fee-vault commits (markets / DropQueue; from the 26th commit 1,000,000 lamports each, `policy.ts`) | top-up ≈ 0.1 per arena for the run | |
| **Total** | **≈ 13 locked** | **≈ 23 at peak** |

## 5. Commands (in order; exact flags filled from the merged build)
1. Re-measure slot time; build `fall_rush_arena.so` at the clean merge commit; record sha256 + size.
2. `solana program deploy programs/target/deploy/fall_rush_arena.so --program-id <arena program keypair path> --max-len 1500000 -u devnet -k <deployer>` (program id `7KUt…gwv4`; never the live id; never `anchor keys sync`).
3. `initialize_config` (game authority = bridge authority).
4. `FR_PROGRAM=arena` keeper setup per arena: `init_arena`, 12 × `init_input` (full size), maps upload + seal, `set_arena(slot_ms = 10)`, LEAD=13, `init_econ` (DropQueue + 5 Markets), delegation to devnet-as.
5. Start gateway + bridge on the server (§6) against devnet-as + devnet; pool = the 2 arenas.
6. Run 5 gated 12-agent matches (house seats scripted); every gate: chain World = preview; settle (receipt, Crown → vault), markets settle, ≥ 1 Chaos Drop.
7. Replay byte-exact offline from the recorded dumps; PROOF table of signatures (commit / reveal / advance, a crank with its CU, a market settle, the Crown mint to the vault, a `claim_crown` if a claim key is bound).

## 6. Hosting and RPC (Akash's decision: outside accounts / public endpoints)
- Gateway + bridge on our server, a subdomain (e.g. `arena.<domain>`), TLS; bridge bound to localhost, only the
  gateway's public API exposed. [AKASH: which server and subdomain.]
- A dedicated rollup RPC is recommended for 2 parallel matches (≈ 68 crank tx/s + 150 ms polls); the public devnet-as
  endpoint for the first matches if Akash declines. [AKASH: provider / key.]
- Monitoring: the gateway's P0 / `beat_stuck` / `p0_suspect` alerts, bridge `Aborted`, 429 counters, fee-payer
  balances, fee-vault balance; logs kept and committed for the proof.

## 7. Rollback
- A stuck match: the bridge's stuck verdict → `abort_match` + `abort_arena` (one tx) → refunds → finalize.
- A bad program: `solana program deploy` of a fixed build (needs a buffer ≈ 9.4 SOL, refunded), or `solana program
  close` to reclaim ≈ 10.4 SOL and stop.
- Nothing touches the live program `4yeh…Dsk4`, arenas 2 / 3, its keepers or fallrush.fun (different program id and PDAs).
