# A6 plan: Arena on devnet (FINAL for the OK — nothing runs without Akash's OK, manual task M-6)

**Status:** final, 2026-11-28 (branch `fin/f-devnet`). Doc 19 Phase F step 1. The deploy itself is M-6: the owner
funds the wallets, writes the approval file, and runs (or lets the session run) `scripts/a6-devnet.sh --execute`.
One OK covers everything in §5; anything outside it is asked again.

Every number below comes from `scripts/a6-devnet.sh --dry-run` (the plan module `tools/arena-bridge/r5/plan.ts`, which
`r5/setup.ts` takes its account list from) and a read-only devnet sample (`docs/proof/a6/sample-20261128T0235Z.json`,
script `docs/proof/a6/measure.mjs`). The full dry-run output for the merged build is
`tools/arena-bridge/test/fixtures/a6-dry-run.txt` (a test keeps it current).

## 1. Measured inputs (read-only RPC, 2026-11-28 02:35 UTC)
| Item | Value | How |
|---|---|---|
| devnet-as slot time | **10.16 ms** (2,022 slots in 20.54 s); 27 Nov: 10.02 ms | `getSlot` 20 s apart |
| devnet-as blockhash | `getLatestBlockhash` p50 **76 ms**, p95 226 ms (10 samples); `lastValidBlockHeight − slot` = **6,000** (≈ 60 s; 27 Nov: invalid after 62.8 s) | |
| Solana devnet slot time | **235 ms** (86 slots in 20.24 s) | `getSlot` 20 s apart |
| Solana devnet blockhash | `getLatestBlockhash` p50 **95 ms**, p95 284 ms | |
| Fee | **5,000 lamports per signature** | `getFeeForMessage` (1-signature transfer, never signed or sent) |
| Rent | **(bytes + 128) × 2,540 × 2** lamports at every size the plan uses, from `getMinimumBalanceForRentExemption` (`docs/proof/a6/rent-devnet.json`) | the old 3,480 rate (earlier drafts; `markets.ts rentExempt`) is 37 % above devnet today |
| Arena program id `7KUt…gwv4` | **free** (no account) | `getAccountInfo` |
| Delegation, Core, committor, VRF, session-keys programs | present, executable | `getAccountInfo` |

→ `set_arena(slot_ms = 10)` (the script re-measures right before `set_arena` and uses the rounded value); decision
window 10 s ≈ 1,000 rollup slots; the bridge re-signs only once a blockhash is dead (≈ 60 s on the rollup).

## 2. Program size
| Build | `.so` | Room under `--max-len 1500000` |
|---|---|---|
| arena merged @ `d02e9df` (W3c + markets + v1.2-P; `docs/proof/a7/p2/builds.txt`, sha256 `8f815709…c6f0d7`) | **1,405,008 B** | 94,992 B |
| + Duel (FIN-03, work in progress, capped by its gate 1) | ≤ 1,450,008 B (≤ +45 KB) | ≥ 49,992 B |

`--max-len 1500000` fits both; the program-data rent is set by max-len, not by the `.so` (7.620879 SOL either way;
the Duel adds only ≈ 47 write transactions, 0.0002 SOL). The Duel can ship in this first deploy or as an upgrade (an
upgrade holds a buffer of the new `.so`'s rent, 7.14–7.37 SOL for 1.405–1.450 MB, refunded when it lands).
[CHECK at deploy: rebuild at the approved commit; the script measures the real `.so` and refuses one over max-len.]

## 3. Wallets: roles and paths (paths only; keys never leave the files)
The owner creates the files (e.g. `solana-keygen new -o <path>`, then `chmod 600`; the bridge refuses a keypair file
readable by others). The session only checks that a path exists.

| Role | Path | Signs | Pays | Fund before `--execute` |
|---|---|---|---|---|
| Deployer = upgrade authority = config admin | `~/.config/fall-rush/arena-devnet/deployer.json` (new) | buffer, writes, deploy, `initialize_config` | program + program data, config | **7.83 SOL** (peak 7.63 + 0.2) |
| Program id keypair | `~/.config/fall-rush/arena/fall_rush_arena-keypair.json` (**exists**; must derive `7KUt…gwv4`) | the deploy only | nothing | 0 |
| Game authority = bridge authority | `~/.config/fall-rush/devnet-game-authority.json` (**exists**) — see open question 1 | maps, arenas, inputs, econ, delegation, `set_input_lead`, treasury, `create_match` / `delegate_match`, the bridge's authority lane | all set-up rent; Match rent | **1.69 SOL** (peak 1.49 + 0.2) |
| Bridge decide payer (decision lane + Solana lane) | `~/.config/fall-rush/arena-devnet/bridge-decide-payer.json` (new) | fee payer of the lifecycle tx; DropQueue top-ups | Solana fees, 0.072 SOL top-up per arena | **0.65 SOL** (the bridge skips a top-up that would leave it < 0.5) |
| Bridge crank payer (crank lane, rollup only) | `~/.config/fall-rush/arena-devnet/bridge-crank-payer.json` (new) | cranks | 0 (rollup tx are free) | **0.1 SOL** [CHECK devnet-as payer rules] |
| Seat master (HKDF, CP-03) | `~/.config/fall-rush/arena-devnet/seat-master.env` (new: `ARENA_SEAT_MASTER=<openssl rand -hex 32>`, 0600) | nothing (derives the seat keys; seats hold no SOL) | — | 0 |
| House claim-only wallet (FIN-01) | `~/.config/fall-rush/arena-devnet/house-claim.pub` (new: **one base58 public key**, `chmod 400`; its secret stays with the owner, never on the server) | the one real `claim_crown` | its fee | **0.01 SOL** |

The gateway gets `ARENA_HOUSE_CLAIM_PUBKEY_FILE` = that `.pub` and `ARENA_HOUSE_CLAIM_PIN` = the same key. The claim
wallet must never be a play, crank or authority key (lib.rs refuses a human join whose wallet is a seat's).
`--execute` reads only the deployer, program id and game authority (through the solana CLI and `setup.ts`).

## 4. Cost (devnet SOL, measured rent; 2 pool arenas, 10 matches budgeted = the 5 gated matches + 5 spare)
| Item | SOL | Kind |
|---|---|---|
| Program data (`--max-len 1500000`, 1,500,045 B) | **7.620879** | locked, **refundable** (`solana program close`) |
| Deploy buffer (the CLI funds it with the program-data rent; the deploy instruction drains it back to the deployer before paying the program data) | 7.620879 | **transient**: never held together with the program data |
| Program account 36 B + config 151 B | 0.002250 | locked |
| 5 map blobs (shared by both arenas: 53,816 + 43,640 + 17,880 + 18,468 + 7,068 B) | 0.718881 | locked |
| Per arena: arena 1,624 + world 2,256 + event log 6,448 + 12 InputBufs × 568 + 5 Markets × 3,288 + DropQueue 416 B | 0.186376 | locked |
| Per arena: 21 delegation records (96 B) + metadata (67–100 B) | 0.047320 | locked (returned only on undelegation; none planned) |
| ArenaVault `["vault", arena]` | 0 | never created (vault.rs: a signing PDA only) |
| Treasury PDA (Crown Core-asset rent ≈ 0.0042 each) | 0.100000 | spent |
| Per match: Match 1,408 B (never closed: the vault record) | 0.007803 | locked |
| Per match: Match delegation record + metadata | 0.002205 | refundable (at the finalize) |
| Per match: undelegation (MagicBlock 0.003 + 0.001 per extra commit, upper bound) | ≤ 0.007000 | spent [CHECK on match 1] |
| Per arena once: DropQueue top-up (12 matches of fee-vault commits, 6 × 0.001 from the 26th commit) | 0.072000 | spent |
| Fees: 1,723 Solana tx (1,464 program writes of ≈ 960 B, 158 map chunks, 42 delegations, 20 per-match, …) | 0.008750 | spent |
| Per match on the rollup: ≈ 11.9k tx (cranks ≈ 95 %; A3 §11, R4: 11.2k–17.4k sent) | 0 | rollup tx are free |

| Total (10 matches) | SOL |
|---|---|
| **Peak** (all wallets at once; deployer 7.63 · game authority 1.49 · decide payer 0.14) | **9.27** |
| **Locked** (rent in accounts, not recoverable) | **1.27** |
| **Refundable** (program data 7.62 via program close + match delegation 0.02) | **7.64** |
| **Spent** (treasury 0.10, top-ups 0.14, undelegation ≤ 0.07, fees 0.01) | **0.32** |
| **Fund** (peak + keeps; the approval file's `budget_sol` must be ≥ this) | **10.28** |

Set-up alone (no matches): peak 8.95 SOL, the deployer's need is the same 7.83. Per extra match ≈ 0.017 SOL (0.008
locked). The earlier drafts said ≈ 19.9 at peak: they added a separate ≈ 9.4 buffer on top of the program data (the
loader drains the buffer first: `solana-bpf-loader-program` 3.1 `DeployWithMaxDataLen`) and used the old rent rate.

## 5. Commands (in order; `scripts/a6-devnet.sh` prints and runs exactly these)
0. Owner (M-6): create the wallet files of §3, fund them, rebuild `programs/target/deploy/fall_rush_arena.so` at the
   approved commit (`--features arena`, no `localnet`), then write the approval file, e.g.
   `~/.config/fall-rush/arena-devnet/a6-approved.txt`:
   ```
   commit=<git rev-parse HEAD of the checkout that runs it>
   budget_sol=11
   so_sha256=<shasum -a 256 programs/target/deploy/fall_rush_arena.so>
   ```
1. `scripts/a6-devnet.sh --dry-run`: read it; the last lines are each wallet's need and the budget.
2. `A6_APPROVED=~/.config/fall-rush/arena-devnet/a6-approved.txt scripts/a6-devnet.sh --execute`. Before sending
   anything it refuses (exit 3) unless: the file names this exact commit, a budget ≥ the plan's and the `.so`'s sha256;
   the `.so` fits max-len, contains the `7KUt…gwv4` id bytes and not the live id, and has the arena-only instructions
   (`Instruction: AdvanceBeat` / `CommitIntent` / `ClaimCrown`, i.e. `--features arena`); the tree is clean; the base
   RPC's genesis hash is devnet's (`EtWTRABZ…rkZBG`); every wallet path (resolved with realpath) is outside
   `~/Downloads/FallRush` and exists (deployer, program id, game authority; plus both bridge payers and the house claim
   `.pub` when matches are budgeted); the program keypair derives `7KUt…gwv4`; that id has no account yet (first
   deploy only); the rollup slot time re-measured is an integer 1..255 ms. It stops (exit 4) if any of those wallets
   holds less than its need. Only then does it run:
   1. `solana program deploy programs/target/deploy/fall_rush_arena.so --program-id ~/.config/fall-rush/arena/fall_rush_arena-keypair.json --max-len 1500000 --upgrade-authority <deployer> -k <deployer> -u https://api.devnet.solana.com --use-rpc --max-sign-attempts 60`
   2. `R5_NET=devnet R5_ADMIN=<deployer> R5_AUTHORITY=<game authority> R5_VALIDATOR=MAS1Dt9qreoRMQ14YQuhg8UTZMMzDdKhmkZMECCzk57 R5_BASE_RPC=https://api.devnet.solana.com R5_ER_RPC=https://devnet-as.magicblock.app R5_SLOT_MS=<measured> R5_TREASURY_LAMPORTS=100000000 R5_ARENAS=1,2 R5_PARTS=1 R5_LEAD=13 R5_STATE=~/.local/state/fall-rush/arena-devnet node tools/arena-bridge/r5/setup.ts`
      (idempotent: a re-run skips what exists; `R5_NET=devnet` disables every airdrop and the harness bettor)
   3. `solana program show 7KUt…gwv4` and `solana program show --buffers` (expect none); balances after; all of it
      in `docs/proof/a6/execute-<time>-<commit>.log` (public keys and signatures only).

   Never: `anchor keys sync`, an airdrop, the live program `4yeh…Dsk4`, its arenas 2 / 3, fallrush.fun.
3. Gateway + bridge + relay + spectator on the server (§6, `infra/arena/`), pool = arenas 1, 2. The bridge runs with
   `ARENA_NET=devnet` (app.ts `devnetProblems` + `checkDevnetGenesis`: every RPC / key path explicit, remote, not
   mainnet, not the live program, not the local validator / test VRF queue, no dev keys, key paths outside
   `~/Downloads/FallRush`, base genesis = devnet), with `ER_VALIDATOR=MAS1…`,
   `VRF_QUEUE=5hBR571xnXppuCPveTrctfTU7tJLSN94nq7kv7FRK5Tc`, `ARENA_IDS=1,2`.
4. 5 gated 12-agent matches (house seats); every gate: chain World = preview; settle (receipt, Crown → vault), markets
   settle, ≥ 1 Chaos Drop; one real `claim_crown` by the house claim wallet (FIN-01).
5. Replay byte-exact offline from the recorded dumps; PROOF table (commit / reveal / advance, a crank with its CU, a
   market settle, the Crown mint to the vault, the `claim_crown`).

## 6. Hosting and RPC (owner's decision, M-7)
- Gateway + bridge + mobile relay on our server, a subdomain that is not fallrush.fun (e.g. `arena.<domain>`), TLS;
  the bridge and the gateway bind localhost, only the gateway's public API and the relay's `wss://` are exposed.
  Draft units / compose: `infra/arena/` (nothing deployed). [AKASH: which server and subdomain.]
- A dedicated rollup RPC is recommended for 2 parallel matches (≈ 68 crank tx/s + 150 ms polls); the public devnet-as
  endpoint for the first matches if Akash declines. [AKASH: provider / key.]
- Monitoring: the gateway's P0 / `beat_stuck` / `p0_suspect` alerts, bridge `Aborted`, `treasury_low`,
  `ALERT_dropq_runway`, 429 counters, payer balances; logs kept and committed for the proof.

## 7. Rollback
- A stuck match: the bridge's stuck verdict → `abort_match` + `abort_arena` (one tx) → refunds → finalize.
- A failed deploy: the buffer keeps its lamports. Resume with `solana program deploy … --buffer <buffer keypair>` (the
  CLI prints the seed phrase to recover it), or reclaim it: `solana program close --buffers -k <deployer> -u devnet`.
- A bad program: upgrade with a fixed build (`solana program deploy <fixed .so> --program-id 7KUt… --upgrade-authority
  <deployer>`; one buffer ≈ 7.1–7.4 SOL held until it lands, then refunded), or stop for good: `solana program close
  7KUt… --recipient <deployer> -u devnet` returns the 7.62 SOL program data (the id can never be reused; the arenas,
  maps and Matches stay as dead accounts, ≈ 1.27 SOL not recoverable).
- The upgrade authority stays the deployer file; never `--final`. Losing that file loses upgrades and the close.
- Nothing touches the live program `4yeh…Dsk4`, arenas 2 / 3, its keepers or fallrush.fun (different program id and PDAs).

## 8. Claims (doc 16 §1 as updated by doc 17; use word for word)
- "Agents choose a strategy each beat; our engine executes it with the same physics human players use. The 3D view replays what the server and the chain decided."
- "All four rounds are computed beat by beat by our Solana program on a MagicBlock Ephemeral Rollup, which decides who qualifies, crowns the champion, settles the markets and mints the Crown. Every agent's strategy is committed and revealed on-chain before its beat runs."
- "Final game plans and the caster's predictions are sealed on MagicBlock's Private Ephemeral Rollup until they're revealed. Strategies are hidden from rivals and bettors; our gateway receives them in order to commit them."
- "Devnet test chips; no real-money value."
- House Crowns (FIN-01, CP-02 model A): "house champion, operator-claimed".
- **If the gated-Final kill switch fired:** "The Final's decisions are committed on-chain and the Final is re-verified on a MagicBlock rollup after the match."
- **Never:** "fully on-chain", "cheat-proof", "trustless gameplay", "hidden from everyone", "proof of human".
- "On Solana devnet" + the PROOF links only after the Phase F gate passes; until then the claims describe the local
  MagicBlock stack (R5).

## 9. Open questions for the owner
1. **Game authority:** `~/.config/fall-rush/devnet-game-authority.json` is also the **live program's** game authority
   (`scripts/fc-devnet-upgrade.sh`). Reusing it mixes the Arena's spend with the live keepers' wallet (keeper alert at
   0.3 SOL). Recommended: a new `~/.config/fall-rush/arena-devnet/game-authority.json` (`A6_GAME_AUTHORITY=<path>`).
2. Arena ids **1, 2** on the new program (R5 used 5, 6 locally); any u8 works.
3. Fund ≈ 10.3 SOL in total (devnet faucet limits per request; your transfers).
4. Duel (FIN-03) in the first deploy or as an upgrade later (≈ 7.4 SOL held during the upgrade, refunded).
5. Server, subdomain, rollup RPC provider (§6, M-7).
