// R5 / FIN-01: claim a settled match's vault Crown with the house claim key (programs/fall_rush/src/vault.rs
// `claim_crown`): an Ed25519 precompile instruction with exactly one signature, every offset inside itself (instruction
// index u16::MAX), over `claim_message`, right before `claim_crown(callsign)`.
//
//   claim_message = "fallrush-arena-claim-v1" ‖ program id ‖ cluster u8 (0 = the localnet build, 1 = devnet)
//                   ‖ arena ‖ match ‖ asset ‖ claimant ‖ len u8 ‖ callsign
//   claim_crown accounts: claimant (signer, w), match (w), asset (w), vault ["vault", arena], mpl-core, system,
//                         instructions sysvar
//
// CLI (local stack only; the lead runs it, never against devnet without Akash's OK):
//   node --no-warnings tools/arena-bridge/r5/claim.ts --match <Match PDA> --callsign <champion seat id> \
//        --claim-keypair <run>/scratch/house-claim-keypair.json [--cluster 0]
// The claimant is the claim key itself (it pays the Core transfer). Prints JSON (public keys and the signature only).
import { Ed25519Program, Keypair, PublicKey, SYSVAR_INSTRUCTIONS_PUBKEY, SystemProgram, TransactionInstruction } from "@solana/web3.js";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { ARENA_PROGRAM_ID, Pdas, disc } from "../src/ix.ts";
import { MATCH, RFLAG, XFLAG } from "../src/layout.ts";
import type { Rpc } from "../src/rpc.ts";

export const CLAIM_DOMAIN = Buffer.from("fallrush-arena-claim-v1");
export const AGENT_DOMAIN = Buffer.from("fallrush-arena-agent-v1");
export const MPL_CORE = new PublicKey("CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d");
const RECEIPT = MATCH.RECEIPT, CROWN = MATCH.RECEIPT_CROWN;

/** vault.rs `claim_message` byte for byte. */
export function claimMessage(o: { program?: PublicKey; cluster: number; arena: PublicKey; match: PublicKey; asset: PublicKey; claimant: PublicKey; callsign: string }): Buffer {
  const cs = Buffer.from(o.callsign);
  if (!/^[A-Za-z0-9_-]{1,32}$/.test(o.callsign)) throw new Error("callsign: 1-32 of [A-Za-z0-9_-]");
  return Buffer.concat([CLAIM_DOMAIN, (o.program ?? ARENA_PROGRAM_ID).toBuffer(), Buffer.from([o.cluster]), o.arena.toBuffer(), o.match.toBuffer(), o.asset.toBuffer(), o.claimant.toBuffer(), Buffer.from([cs.length]), cs]);
}

/** sha256(AGENT_DOMAIN ‖ callsign)[..16]: the id16 the receipt records per slot. */
export const agentId16 = (callsign: string) => createHash("sha256").update(AGENT_DOMAIN).update(callsign).digest().subarray(0, 16);

/** The two instructions: Ed25519 precompile (one signature, all inside itself) + claim_crown(callsign). */
export function claimIxs(o: { program?: PublicKey; cluster: number; arena: PublicKey; match: PublicKey; asset: PublicKey; claimant: PublicKey; claimKey: Keypair; callsign: string }): TransactionInstruction[] {
  const program = o.program ?? ARENA_PROGRAM_ID;
  const msg = claimMessage({ ...o, program });
  const ed = Ed25519Program.createInstructionWithPrivateKey({ privateKey: o.claimKey.secretKey, message: msg });
  const cs = Buffer.alloc(32); Buffer.from(o.callsign).copy(cs);
  const vault = new Pdas(program).vault(o.arena);
  const claim = new TransactionInstruction({
    programId: program,
    keys: [
      { pubkey: o.claimant, isSigner: true, isWritable: true }, { pubkey: o.match, isSigner: false, isWritable: true },
      { pubkey: o.asset, isSigner: false, isWritable: true }, { pubkey: vault, isSigner: false, isWritable: false },
      { pubkey: MPL_CORE, isSigner: false, isWritable: false }, { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: SYSVAR_INSTRUCTIONS_PUBKEY, isSigner: false, isWritable: false },
    ],
    data: Buffer.concat([disc("claim_crown"), cs]),
  });
  return [ed, claim];
}

/** What claim_crown checks before the signature, read from the Match on Solana (so a bad claim fails here, not on chain). */
export function claimable(d: Buffer, callsign: string): { arena: PublicKey; asset: PublicKey; claimKey: PublicKey; slot: number } {
  if (d[MATCH.STATUS] !== 5) throw new Error("the Match is not Completed");
  const x = d[MATCH.EXT + 2];
  if (!(d[RECEIPT] & RFLAG.CROWN_MINTED) || !(x & XFLAG.VAULT)) throw new Error("no vault Crown on this receipt (CROWN_MINTED + VAULT needed)");
  if (x & XFLAG.CLAIMED) throw new Error("already claimed");
  const slot = d[MATCH.CHAMPION];
  if (slot >= 12) throw new Error("no champion");
  if (!d.subarray(MATCH.EXT + 36 + 16 * slot, MATCH.EXT + 52 + 16 * slot).equals(agentId16(callsign))) throw new Error("the callsign is not the champion's (id16)");
  const claimKey = new PublicKey(d.subarray(MATCH.RECEIPT_WALLETS + 32 * slot, MATCH.RECEIPT_WALLETS + 32 * slot + 32));
  return { arena: new PublicKey(d.subarray(MATCH.EXT + 4, MATCH.EXT + 36)), asset: new PublicKey(d.subarray(CROWN, CROWN + 32)), claimKey, slot };
}

/** Local stack only: the base RPC URL must be localhost / 127.0.0.1 (never devnet without Akash's OK). */
export const isLocalRpc = (url: string) => /^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?(\/|$)/.test(url);

/** Reads the Match on Solana, checks it, sends the claim (the claim key is the claimant). Local stack only: refuses a
 * non-local `baseUrl` before any request. */
export async function claimCrownOnChain(o: { base: Rpc; baseUrl: string; match: PublicKey; callsign: string; claimKey: Keypair; cluster?: number }): Promise<{ sig: string; err: unknown; asset: string; claimant: string; slot: number }> {
  if (!isLocalRpc(o.baseUrl)) throw new Error("claim_crown: local stack only (the base RPC must be localhost)");
  const { send } = await import("./lib.ts");
  const a = (await o.base.getMultipleAccounts([o.match.toBase58()])).value[0];
  if (!a) throw new Error("the Match is not on Solana");
  const c = claimable(Buffer.from(a.data), o.callsign);
  if (!c.claimKey.equals(o.claimKey.publicKey)) throw new Error("the claim keypair is not the champion's claim key");
  const ixs = claimIxs({ cluster: o.cluster ?? 0, arena: c.arena, match: o.match, asset: c.asset, claimant: o.claimKey.publicKey, claimKey: o.claimKey, callsign: o.callsign });
  const r = await send(o.base, ixs, [o.claimKey], { cu: 200_000, preflight: true });
  return { sig: r.sig, err: r.err, asset: c.asset.toBase58(), claimant: o.claimKey.publicKey.toBase58(), slot: c.slot };
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const arg = (k: string) => { const i = process.argv.indexOf(`--${k}`); return i > 0 ? process.argv[i + 1] : undefined; };
  const { base, BASE_URL } = await import("./lib.ts");
  const kp = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(readFileSync(arg("claim-keypair") ?? "", "utf8"))));
  const out = await claimCrownOnChain({ base, baseUrl: BASE_URL, match: new PublicKey(arg("match") ?? ""), callsign: arg("callsign") ?? "", claimKey: kp, cluster: Number(arg("cluster") ?? 0) });
  console.log(JSON.stringify(out));
}
