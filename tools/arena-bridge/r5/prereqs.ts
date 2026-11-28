// R5 set-up prerequisites of the bridge's DropQueue top-up (W5 R-9), pure so test/r5-fix.test.ts can pin them.
//
// The top-up is the ephemeral SPL token program's ix 20 (lamports delegated transfer, markets.ts
// lamportsDelegatedTransferIx) paid by the bridge's base payer; it draws on the program's global "rent" lamport pool,
// the PDA ["rent"] of SPLxh1LV… (4RvdEG…, a system account with ≈ 13 SOL on devnet). A fresh local chain has no such
// account: every top-up failed Custom 1 (system: insufficient funds) in the first R5 gate run. setup.ts funds it as
// services/house-agents/realchain/batch.sh does and checks these before any match starts.
import { PublicKey } from "@solana/web3.js";
import { EPHEMERAL_SPL_TOKEN } from "../src/markets.ts";

export const RENT_POOL = PublicKey.findProgramAddressSync([Buffer.from("rent")], EPHEMERAL_SPL_TOKEN)[0];
/** fund the pool to this (as batch.sh: 20 SOL) when it holds less than RENT_POOL_MIN */
export const RENT_POOL_FUND = 20_000_000_000, RENT_POOL_MIN = 1_000_000_000;
/** a payer below this cannot top up (markets.ts dropqTopup keeps 0.5 SOL and wants ≈ 12 matches of fees) */
export const PAYER_MIN = 2_000_000_000;

export interface TopupState { rentPool: number | null; splProgram: { executable: boolean } | null; payers: Record<string, number | null> }

/** What is missing for the top-up to land (empty = ready). */
export function topupPrereqFailures(s: TopupState): string[] {
  const out: string[] = [];
  if (!s.splProgram?.executable) out.push(`the ephemeral SPL token program ${EPHEMERAL_SPL_TOKEN.toBase58()} is not on the base layer`);
  if ((s.rentPool ?? 0) < RENT_POOL_MIN) out.push(`its rent pool ${RENT_POOL.toBase58()} holds ${s.rentPool ?? 0} lamports (< ${RENT_POOL_MIN})`);
  for (const [k, v] of Object.entries(s.payers)) if ((v ?? 0) < PAYER_MIN) out.push(`payer ${k} holds ${v ?? 0} lamports (< ${PAYER_MIN})`);
  return out;
}
