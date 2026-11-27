// Seat keys: deterministic per (cluster, program, arena, match, slot), so a restart keeps committing without storing
// keys (custody: "custodial seats; the operator signs on the agent's behalf", A4 §2). One module, so the custody
// decision (CP ruling) can change the scheme without touching the rest.
//   seed = HKDF-SHA256(ikm = master (32 random bytes, env, separate from the fee payer and the authority),
//                      salt = "fallrush-arena-seat-v1",
//                      info = "fallrush-arena-seat-v1" ‖ genesis hash (32) ‖ program id (32) ‖ arena (32) ‖ match (32) ‖ slot u8,
//                      L = 32) → ed25519 (RFC 8032 seed)
// Seats hold no SOL (the decision lane's payer pays) and get no session token. Key material is never logged.
import { Keypair } from "@solana/web3.js";
import { createHmac, hkdfSync, timingSafeEqual } from "node:crypto";

const DOMAIN = Buffer.from("fallrush-arena-seat-v1");

export class SeatKeys {
  #master: Buffer;
  readonly genesis: Buffer;
  readonly program: Buffer;
  #cache = new Map<string, Keypair>();
  constructor(master: Uint8Array, genesis: Uint8Array, program: Uint8Array) {
    if (master.length !== 32) throw new Error("seat master must be 32 bytes");
    if (Buffer.from(master).every((x) => x === master[0])) throw new Error("seat master is degenerate (all bytes equal)");
    if (genesis.length !== 32 || program.length !== 32) throw new Error("genesis hash and program id are 32 bytes");
    this.#master = Buffer.from(master);
    this.genesis = Buffer.from(genesis);
    this.program = Buffer.from(program);
  }
  seat(arena: Uint8Array, match: Uint8Array, slot: number): Keypair {
    if (!(slot >= 0 && slot < 12)) throw new Error("slot out of range");
    const id = `${Buffer.from(arena).toString("hex")}:${Buffer.from(match).toString("hex")}:${slot}`;
    let k = this.#cache.get(id);
    if (!k) {
      const info = Buffer.concat([DOMAIN, this.genesis, this.program, Buffer.from(arena), Buffer.from(match), Buffer.from([slot])]);
      k = Keypair.fromSeed(new Uint8Array(hkdfSync("sha256", this.#master, DOMAIN, info, 32)));
      this.#cache.set(id, k);
    }
    return k;
  }
  /** The Match id (16 B) of a create job: a pure function of its Idempotency-Key, so a create resumed after a crash
   * lands on the same Match PDA instead of creating a second match. */
  matchId(idempotencyKey: string): Buffer {
    return createHmac("sha256", this.#master).update("fallrush-arena-match-id-v1").update(this.genesis).update(idempotencyKey).digest().subarray(0, 16);
  }
  /** Refuse a master equal to another secret (e.g. the gateway's salt key or a fee payer seed). */
  differsFrom(other: Uint8Array): boolean {
    return other.length !== 32 || !timingSafeEqual(this.#master, Buffer.from(other));
  }
  toJSON() { return { seatKeys: "[redacted]" }; }
}
