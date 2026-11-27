// R5 harness-side shim for the W3c build (cp/e-settle): the bridge has no switch for it from the environment
// (app.ts startFromEnv never sets `w3c`) and its start_sim / start_final pass no econ accounts. This entry point
// patches the three instruction builders the way the proposed bridge patch would (A4 §9.5 B2 / B3), then starts the
// unchanged bridge (../src/main.ts). Used only when scripts/a4-r5.sh runs with --bridge-shim w3c; recorded in run.json.
// It is a stand-in for the patch, not the patch: the real bridge must carry this itself.
import { PublicKey, TransactionInstruction, type AccountMeta } from "@solana/web3.js";
import { ProgramIx, disc, u8, type ArenaKeys } from "../src/ix.ts";

const W = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: false, isWritable: true });
const R = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: false, isWritable: false });
const S = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: true, isWritable: false });
const market = (program: PublicKey, id: number, k: number) => PublicKey.findProgramAddressSync([Buffer.from("market"), Buffer.from([id]), Buffer.from([k])], program)[0];
/** gate.rs start_gated_match → vault::require_econ: remaining = drop_queue, market_0 … market_4 (else 6114). */
const econ = (p: ProgramIx, a: ArenaKeys) => [R(a.drops), ...Array.from({ length: 5 }, (_, k) => R(market(p.p.program, a.id, k)))];
const proto = ProgramIx.prototype as any;
const startSim = proto.startSim, startFinal = proto.startFinal;
proto.startSim = function (this: ProgramIx, auth: PublicKey, a: ArenaKeys, m: PublicKey) { const i: TransactionInstruction = startSim.call(this, auth, a, m); i.keys.push(...econ(this, a)); return i; };
proto.startFinal = function (this: ProgramIx, auth: PublicKey, a: ArenaKeys, m: PublicKey, s: [number, number, number]) { const i: TransactionInstruction = startFinal.call(this, auth, a, m, s); i.keys.push(...econ(this, a)); return i; };
/** W3c join_agent(slot, wallet, callsign[32]) + the Match (writable, last). No claim key from the gateway: wallet = zero. */
proto.joinAgent = function (this: ProgramIx, auth: PublicKey, a: ArenaKeys, slot: number, seat: PublicKey, _wallet: PublicKey, m: PublicKey, callsign?: Uint8Array) {
  const cs = Buffer.alloc(32);
  if (callsign) Buffer.from(callsign).copy(cs, 0, 0, 32);
  return new TransactionInstruction({ programId: this.p.program, keys: [S(auth), W(a.arena), W(a.inputs[slot]), R(seat), R(this.p.program), W(m)], data: Buffer.concat([disc("join_agent"), u8(slot), Buffer.alloc(32), cs]) });
};
process.stderr.write(JSON.stringify({ t: new Date().toISOString(), ev: "r5_shim", what: "w3c join_agent + econ accounts on start_sim / start_final (harness stand-in for the bridge patch)" }) + "\n");
await import("../src/main.ts");
