// Track F: crowd markets + Chaos Drops for Arena matches (docs/arena/interfaces/markets.md). Instruction builders for
// the program's `econ(op, a, b)` / `p6(op, a, b, data)` entry points (programs/fall_rush/src/econ.rs, p6.rs on
// cp/e-settle), the Market / DropQueue decoders, the settlement plan, the fee-vault commit plan and the DropQueue
// top-up rule. Pure functions + builders only: the bridge (bridge.ts) sends them.
//
// The keeper has the same operations (tools/keeper/econ.ts, p6.ts, topup.ts, policy.ts) bound to its own connections
// (lib.ts reads env and opens RPC at import), so they are re-stated here, not imported. Sources per function.
import { PublicKey, SystemProgram, TransactionInstruction } from "@solana/web3.js";
import type { AccountMeta } from "@solana/web3.js";
import { randomBytes } from "node:crypto";
import { DELEGATION_PROGRAM, MAGIC_CONTEXT, MAGIC_PROGRAM, disc, type ArenaKeys, type Pdas } from "./ix.ts";

export const ECON = { INIT_CHIPS: 1, FAUCET: 2, CASHOUT: 3, MINT_CASHOUT: 4, INIT_ECON: 5, OPEN_MARKETS: 6, PLACE_BET: 7, SETTLE: 8, BUY_DROP: 9, WRITE_RECEIPT: 10, MINT_REWARDS: 11 } as const;
export const P6 = { COMMIT_ECON: 16 } as const;
export const MARKETS = 5;
export const ONE_RUSH = 1_000_000n;
/** econ.rs `mstatus` / `label` */
export const MSTATUS = { IDLE: 0, OPEN: 1, SETTLED: 2, PAID: 3 } as const;
export const LABEL = { NONE: 0, PROGRAM: 1, AUTHORITY: 2, CLASSIC_FALLBACK: 3, ABORTED: 4, NO_WINNER: 5 } as const;
export const MKIND = { CHAMPION: 0, FINAL_WINNER: 1, QUALIFY: 2 } as const;
/** `Match.flags` bit set by open_markets (sim.rs MATCH_ECON) */
export const MATCH_ECON = 0x80;
/** Metaplex Core */
export const CORE = new PublicKey("CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d");
/** `Receipt.flags` (econ.rs rflag) at Match offset 295 */
export const RECEIPT_FLAGS = 295, RFLAG_WRITTEN = 1;
/** settle pays at most this many ChipBalances per transaction (keeper settleAndPay) */
export const SETTLE_BATCH = 12;
/** drops (rush_core::drops) */
export const DROP = { TELEGRAPH: 23, MAX_PER_ROUND: 3, COOLDOWN_TICKS: 150, PRICE_RUSH: [0, 50, 40, 30, 40], NAMES: ["", "Lid Frenzy", "Bumper Rain", "Wind Gust", "Sweeper Rush"] } as const;

export const EPHEMERAL_SPL_TOKEN = new PublicKey("SPLxh1LVZzEkX99H6rqYizhytLWPZVV296zyYDPagv2");
export const SESSION_KEYS = new PublicKey("KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5");

// ------------------------------------------------------------------ layouts (account offsets incl. the discriminator)
export const MARKET = { LEN: 3_288, MATCH: 8, ARENA: 40, POOL: 72, WINNING: 80, PAID_TOTAL: 88, VAULT: 96, STAKE: 104, WINNERS: 200, ID: 202, KIND: 203, ROUND: 204, STATUS: 205, LABEL: 206, N_BETS: 207, N_PAID: 208, REFUND: 209, SEALED: 210, BETS: 216, BET: 48 } as const;
export const DQ = { LEN: 416, ARENA: 8, MATCH: 40, POT: 72, SPENT: 80, LAST_TICK: 88, COUNT: 92, BUYS: 96, BUY: 40 } as const;
export const CHIPS = { LEN: 104, WALLET: 8, BALANCE: 40, FAUCET_TOTAL: 48, CASHED: 56, WON: 64, SPENT: 72, FAUCET_AT: 80, BETS_N: 88, DROPS_N: 92, BUMP: 96 } as const;

export interface Bet { wallet: string; amount: bigint; outcome: number; paid: number }
export interface MarketView { match: string; arena: string; pool: bigint; winningStake: bigint; paidTotal: bigint; vault: bigint; stake: bigint[]; winners: number; id: number; kind: number; round: number; status: number; label: number; nBets: number; nPaid: number; refund: number; sealed: number; bets: Bet[] }
const b58at = (d: Buffer, o: number) => new PublicKey(d.subarray(o, o + 32)).toBase58();

export function decodeMarket(d: Buffer): MarketView {
  const n = d[MARKET.N_BETS];
  const bets: Bet[] = [];
  for (let i = 0; i < n; i++) { const o = MARKET.BETS + i * MARKET.BET; bets.push({ wallet: b58at(d, o), amount: d.readBigUInt64LE(o + 32), outcome: d[o + 40], paid: d[o + 41] }); }
  return {
    match: b58at(d, MARKET.MATCH), arena: b58at(d, MARKET.ARENA), pool: d.readBigUInt64LE(MARKET.POOL), winningStake: d.readBigUInt64LE(MARKET.WINNING), paidTotal: d.readBigUInt64LE(MARKET.PAID_TOTAL), vault: d.readBigUInt64LE(MARKET.VAULT),
    stake: Array.from({ length: 12 }, (_, s) => d.readBigUInt64LE(MARKET.STAKE + 8 * s)), winners: d.readUInt16LE(MARKET.WINNERS), id: d[MARKET.ID], kind: d[MARKET.KIND], round: d[MARKET.ROUND],
    status: d[MARKET.STATUS], label: d[MARKET.LABEL], nBets: n, nPaid: d[MARKET.N_PAID], refund: d[MARKET.REFUND], sealed: d[MARKET.SEALED], bets,
  };
}
export interface DropBuy { by: string; tick: number; kind: number }
export interface DropQueueView { arena: string; match: string; pot: bigint; spent: bigint; lastTick: number; count: number; buys: DropBuy[] }
export function decodeDropQueue(d: Buffer): DropQueueView {
  const count = d[DQ.COUNT];
  const buys = Array.from({ length: Math.min(count, 8) }, (_, i) => { const o = DQ.BUYS + i * DQ.BUY; return { by: b58at(d, o), tick: d.readUInt32LE(o + 32), kind: d[o + 36] }; });
  return { arena: b58at(d, DQ.ARENA), match: b58at(d, DQ.MATCH), pot: d.readBigUInt64LE(DQ.POT), spent: d.readBigUInt64LE(DQ.SPENT), lastTick: d.readUInt32LE(DQ.LAST_TICK), count, buys };
}

// ------------------------------------------------------------------ PDAs
export class EconPdas {
  readonly p: Pdas;
  constructor(p: Pdas) { this.p = p; }
  private of(seeds: (Buffer | Uint8Array)[], prog = this.p.program) { return PublicKey.findProgramAddressSync(seeds, prog)[0]; }
  /** `["market", [arena id], [k]]`: the arena's number, not its key (econ.rs) */
  market(id: number, k: number) { return this.of([Buffer.from("market"), Buffer.from([id]), Buffer.from([k])]); }
  markets(id: number) { return Array.from({ length: MARKETS }, (_, k) => this.market(id, k)); }
  chips(wallet: PublicKey) { return this.of([Buffer.from("chips"), wallet.toBuffer()]); }
  /** MagicBlock core 2.0: the validator's fee vault (keeper p6.ts `magicFeeVault`) */
  feeVault(validator: PublicKey) { return this.of([Buffer.from("magic-fee-vault"), validator.toBuffer()], DELEGATION_PROGRAM); }
  /** SessionTokenV2 address (session-keys 3.1.1): `["session_token_v2", target program, signer, authority]` */
  sessionToken(signer: PublicKey, wallet: PublicKey) { return this.of([Buffer.from("session_token_v2"), this.p.program.toBuffer(), signer.toBuffer(), wallet.toBuffer()], SESSION_KEYS); }
}

// ------------------------------------------------------------------ instructions
const W = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: false, isWritable: true });
const R = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: false, isWritable: false });
const u64 = (v: bigint | number) => { const b = Buffer.alloc(8); b.writeBigUInt64LE(BigInt(v)); return b; };

export class EconIx {
  readonly p: Pdas;
  readonly e: EconPdas;
  constructor(p: Pdas) { this.p = p; this.e = new EconPdas(p); }
  /** `econ(op, a, b)`: one declared account (`signer`, writable signer), the rest remaining (IDL) */
  econ(signer: PublicKey, op: number, a: bigint | number, b: bigint | number, rest: AccountMeta[]) {
    return new TransactionInstruction({ programId: this.p.program, keys: [{ pubkey: signer, isSigner: true, isWritable: true }, ...rest], data: Buffer.concat([disc("econ"), Buffer.from([op]), u64(a), u64(b)]) });
  }
  p6(signer: PublicKey, op: number, a: bigint | number, b: bigint | number, data: Uint8Array, rest: AccountMeta[]) {
    return new TransactionInstruction({ programId: this.p.program, keys: [{ pubkey: signer, isSigner: true, isWritable: true }, ...rest], data: Buffer.concat([disc("p6"), Buffer.from([op]), u64(a), u64(b), Buffer.from(data)]) });
  }
  /** Solana, game authority: `[config, arena, target (w), system]`; k 0..4 = Market k, 5 = DropQueue */
  initEcon(auth: PublicKey, k: ArenaKeys, i: number) {
    return this.econ(auth, ECON.INIT_ECON, k.id, i, [R(this.p.config()), R(k.arena), W(i < MARKETS ? this.e.market(k.id, i) : k.drops), R(SystemProgram.programId)]);
  }
  /** ER, arena authority: `[arena, drop_queue (w), market 0..4 (w), match (w)]` */
  openMarkets(auth: PublicKey, k: ArenaKeys, m: PublicKey) {
    return this.econ(auth, ECON.OPEN_MARKETS, 0, 0, [R(k.arena), W(k.drops), ...this.e.markets(k.id).map(W), W(m)]);
  }
  /** ER, anyone: `[chips (w), market (w), match, arena, world, (session token)]`; a = slot, b = micro-RUSH */
  placeBet(signer: PublicKey, wallet: PublicKey, k: ArenaKeys, market: number, m: PublicKey, outcome: number, amount: bigint, sessionToken?: PublicKey) {
    const rest = [W(this.e.chips(wallet)), W(this.e.market(k.id, market)), R(m), R(k.arena), R(k.world)];
    if (sessionToken) rest.push(R(sessionToken));
    return this.econ(signer, ECON.PLACE_BET, outcome, amount, rest);
  }
  /** ER, anyone: `[chips (w), drop_queue (w), arena, world, (session token)]`; a = kind 1..4 */
  buyDrop(signer: PublicKey, wallet: PublicKey, k: ArenaKeys, kind: number, sessionToken?: PublicKey) {
    const rest = [W(this.e.chips(wallet)), W(k.drops), R(k.arena), R(k.world)];
    if (sessionToken) rest.push(R(sessionToken));
    return this.econ(signer, ECON.BUY_DROP, kind, 0, rest);
  }
  /** ER, permissionless: `[market (w), match, chips… (w)]` settles once and pays those wallets */
  settle(signer: PublicKey, k: ArenaKeys, market: number, m: PublicKey, wallets: string[]) {
    return this.econ(signer, ECON.SETTLE, 0, 0, [W(this.e.market(k.id, market)), R(m), ...wallets.map((w) => W(this.e.chips(new PublicKey(w))))]);
  }
  /** ER, permissionless: `[match (w), arena, world, drop_queue, market 0..4, map 0..4]` (no sealed escrow: P6 not driven) */
  /** Solana, permissionless `mint_rewards` (econ op 11) — the retry after finalize. W3c: a VAULT receipt's Crown is
   * `what = 13` with owner = the ArenaVault PDA `["vault", arena]`, never what = 0 to the claim key (keeper econ.ts). */
  mintRewards(signer: PublicKey, m: PublicKey, what: number, owner: PublicKey) {
    return this.econ(signer, ECON.MINT_REWARDS, what, 0, [W(m), W(this.p.crown(m)), R(owner), W(this.p.treasury()), R(this.p.assets()), R(CORE), R(SystemProgram.programId)]);
  }
  writeReceipt(signer: PublicKey, k: ArenaKeys, m: PublicKey) {
    return this.econ(signer, ECON.WRITE_RECEIPT, 0, 0, [W(m), R(k.arena), R(k.world), R(k.drops), ...this.e.markets(k.id).map(R), ...k.maps.map(R)]);
  }
  /** ER, any payer, `p6` op 16 with **a = 1** (fee vault): `[account (w)…, drop_queue payer (w), magic_context (w),
   * magic_fee_vault (w), magic_program]`. Never a = 0 (10-commit cap, doc 17 §8). */
  commitEcon(signer: PublicKey, k: ArenaKeys, accounts: PublicKey[], validator: PublicKey) {
    return this.p6(signer, P6.COMMIT_ECON, 1, 0, new Uint8Array(32), [...accounts.map(W), W(k.drops), W(MAGIC_CONTEXT), W(this.e.feeVault(validator)), R(MAGIC_PROGRAM)]);
  }
}

/** Solana: lamports to a DELEGATED account through the Ephemeral SPL Token program (ix 20). Same encoding as
 * tools/keeper/topup.ts `lamportsDelegatedTransferIx` (ephemeral-rollups-sdk 0.20.0). */
export function lamportsDelegatedTransferIx(payer: PublicKey, destination: PublicKey, amount: bigint, salt: Uint8Array = randomBytes(32)): TransactionInstruction {
  if (amount < 0n) throw new Error("amount must be non-negative");
  if (salt.length !== 32) throw new Error("salt must be exactly 32 bytes");
  const pda = (seeds: Buffer[], prog: PublicKey) => PublicKey.findProgramAddressSync(seeds, prog)[0];
  const rent = pda([Buffer.from("rent")], EPHEMERAL_SPL_TOKEN);
  const lamports = pda([Buffer.from("lamports"), payer.toBuffer(), destination.toBuffer(), Buffer.from(salt)], EPHEMERAL_SPL_TOKEN);
  const data = Buffer.alloc(41);
  data[0] = 20;
  data.writeBigUInt64LE(amount, 1);
  Buffer.from(salt).copy(data, 9);
  return new TransactionInstruction({
    programId: EPHEMERAL_SPL_TOKEN,
    keys: [
      { pubkey: payer, isSigner: true, isWritable: true },
      W(rent), W(lamports), R(EPHEMERAL_SPL_TOKEN),
      W(pda([Buffer.from("buffer"), lamports.toBuffer()], EPHEMERAL_SPL_TOKEN)),
      W(pda([Buffer.from("delegation"), lamports.toBuffer()], DELEGATION_PROGRAM)),
      W(pda([Buffer.from("delegation-metadata"), lamports.toBuffer()], DELEGATION_PROGRAM)),
      R(DELEGATION_PROGRAM), R(SystemProgram.programId), W(destination),
      R(pda([Buffer.from("delegation"), destination.toBuffer()], DELEGATION_PROGRAM)),
    ],
    data,
  });
}

// ------------------------------------------------------------------ plans (pure)
/** What settling one market still needs: `null` = nothing (PAID, or the market is not this match's); else the wallet
 * batches for `settle` calls (one empty batch for a market without bets, or one that only needs its status moved). */
export function settleBatches(mk: MarketView, match: string, per = SETTLE_BATCH): string[][] | null {
  if (mk.match !== match) return null;
  if (mk.status === MSTATUS.PAID) return null;
  const unpaid = [...new Set(mk.bets.filter((b) => !b.paid).map((b) => b.wallet))];
  if (!unpaid.length) return [[]];
  const out: string[][] = [];
  for (let i = 0; i < unpaid.length; i += per) out.push(unpaid.slice(i, i + per));
  return out;
}

/** Chips owed to bet `b` of a settled market (econ.rs `owed`): refund = stake; else pro rata of the whole pool. */
export function owed(mk: Pick<MarketView, "refund" | "winners" | "winningStake" | "pool">, b: Pick<Bet, "amount" | "outcome">): bigint {
  if (mk.refund === 1) return b.amount;
  if (((mk.winners >> b.outcome) & 1) === 0 || mk.winningStake === 0n) return 0n;
  return (b.amount * mk.pool) / mk.winningStake;
}

/** Pari-mutuel odds for the clients (markets.md §6): payout per staked unit if `o` wins; null when nobody backs it. */
export function odds(mk: Pick<MarketView, "pool" | "stake">): (number | null)[] {
  return mk.stake.map((s) => (s === 0n ? null : Number((mk.pool * 1000n) / s) / 1000));
}

/** MagicBlock commit fee from the 26th commit of an account (tools/keeper/policy.ts COMMIT_FEE_LAMPORTS; MagicBlock
 * docs re-read 2026-11-27) and the 6 econ accounts committed per match. */
export const COMMIT_FEE_LAMPORTS = 1_000_000, ECON_ACCOUNTS = 6;
/** Lamports to send to the DropQueue (0 = enough): same rule as tools/keeper/policy.ts `dropqTopup` (top up when it
 * holds fewer than `minMatches` matches of commit fees above rent, to `topupMatches`; never below `walletKeep`). */
export function dropqTopup(dropqLamports: number, rent: number, walletLamports: number, walletKeep = 500_000_000, minMatches = 3, topupMatches = 12): number {
  const perMatch = COMMIT_FEE_LAMPORTS * ECON_ACCOUNTS;
  const spare = Math.max(0, dropqLamports - rent);
  if (spare >= minMatches * perMatch) return 0;
  const want = topupMatches * perMatch - spare;
  return walletLamports - want >= walletKeep ? want : 0;
}
/** Solana rent exemption (lamports) for `len` data bytes: (len + 128) × 3,480 × 2. */
export const rentExempt = (len: number) => (len + 128) * 3_480 * 2;

/** New DropQueue purchases of this match since `seen` (the bridge pushes them as `DropBought`). */
export function newDrops(dq: DropQueueView | null, match: string, seen: number): { index: number; buy: DropBuy }[] {
  if (!dq || dq.match !== match) return [];
  const out: { index: number; buy: DropBuy }[] = [];
  for (let i = seen; i < dq.buys.length; i++) out.push({ index: i, buy: dq.buys[i] });
  return out;
}
