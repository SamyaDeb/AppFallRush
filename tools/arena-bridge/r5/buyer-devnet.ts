// A6 devnet (Phase F step 4): the drop buyer / bettor of the gated matches (setup.ts devnet mode skips it: no airdrop
// there). Idempotent: the buyer keypair in R5_STATE/keys/buyer.json (0600, created when missing; never printed), SOL for
// its ChipBalance rent + delegation by a plain transfer from the game authority (R5_AUTHORITY) only when the buyer holds
// less than R5_BUYER_MIN_LAMPORTS and the authority keeps R5_AUTHORITY_KEEP_LAMPORTS, then init_chips + delegate (kind 6,
// to R5_VALIDATOR) on Solana devnet and the 1,000 RUSH faucet on the rollup. Prints public keys, signatures and lamports.
import { PublicKey, SystemProgram } from "@solana/web3.js";
import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Keypair } from "@solana/web3.js";
import { E, I, X, base, er, info, loadKp, must, send, waitFor } from "./lib.ts";

if (process.env.R5_NET !== "devnet") throw new Error("buyer-devnet.ts: R5_NET=devnet only");
for (const k of ["R5_STATE", "R5_AUTHORITY", "R5_VALIDATOR", "R5_BASE_RPC", "R5_ER_RPC"]) if (!process.env[k]) throw new Error(`${k} must be set`);
const STATE = process.env.R5_STATE!;
const MIN = Number(process.env.R5_BUYER_MIN_LAMPORTS ?? 15_000_000);
const FUND = Number(process.env.R5_BUYER_FUND_LAMPORTS ?? 20_000_000);
const KEEP = Number(process.env.R5_AUTHORITY_KEEP_LAMPORTS ?? 150_000_000);
const authority = loadKp(process.env.R5_AUTHORITY!);
const p = join(STATE, "keys/buyer.json");
if (!existsSync(p)) { const k = Keypair.generate(); writeFileSync(p, JSON.stringify(Array.from(k.secretKey)), { mode: 0o600 }); }
const buyer = loadKp(p);
const bal = async (k: PublicKey) => (await base.t("getBalance", [k.toBase58(), { commitment: "confirmed" }])).value as number;
const out: any = { buyer: buyer.publicKey.toBase58(), chips: X.chips(buyer.publicKey).toBase58(), sigs: {} };
const chips = X.chips(buyer.publicKey);
let ci = await info(base, chips);
const b0 = await bal(buyer.publicKey);
out.buyerLamportsBefore = b0;
if (!ci && b0 < MIN) {
  const need = FUND - b0, a = await bal(authority.publicKey);
  if (a - need < KEEP) throw new Error(`the game authority would keep ${a - need} lamports < ${KEEP}: not funding the buyer`);
  out.sigs.fund = await must(base, [SystemProgram.transfer({ fromPubkey: authority.publicKey, toPubkey: buyer.publicKey, lamports: need })], [authority], "fund buyer");
  out.funded = need;
}
if (!ci) { out.sigs.initDelegate = await must(base, [E.initChips(buyer.publicKey), I.delegateSim(buyer.publicKey, 6, 0, 0, chips)], [buyer], "init+delegate chips"); }
else if (ci.owner === new PublicKey("7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4").toBase58()) out.sigs.delegate = await must(base, [I.delegateSim(buyer.publicKey, 6, 0, 0, chips)], [buyer], "delegate chips");
const onEr = await waitFor(() => info(er, chips), 90_000, 1000);
if (!onEr) throw new Error("the buyer's ChipBalance never appeared on the rollup");
const bal0 = onEr.data.readBigUInt64LE(40);
out.chipsBefore = bal0.toString();
if (bal0 < 100_000_000n) {
  const f = await send(er, [E.faucet(buyer.publicKey)], [buyer]);
  out.faucet = f.err ? { err: f.err } : { sig: f.sig };
}
const after = await waitFor(() => info(er, chips), 10_000, 500);
out.chipsAfter = after ? after.data.readBigUInt64LE(40).toString() : null;
out.buyerLamportsAfter = await bal(buyer.publicKey);
console.log(JSON.stringify(out));
process.exit(0);
