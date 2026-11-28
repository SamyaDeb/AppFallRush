// R5 harness library (critical path item 6): raw instructions for the local set-up the bridge does not do (config,
// arenas, maps, InputBufs, delegation, econ, chips, drops, bets, settle, receipt), a confirmed sender, chain readers,
// World::hash (FNV-1a 64 over the canonical World bytes, rush-core `vectors::Fnv`). No Anchor client: discriminators
// are sha256("global:<name>")[..8] and the arguments are Borsh, account lists from
// docs/arena/interfaces/fall_rush_arena.json (the same file the keeper's IDL client reads), as tools/arena-bridge/src/ix.ts.
// Reuses the bridge's own layouts / PDAs / RPC client read-only (../src). Local stack only.
import { Keypair, PublicKey, SystemProgram, Transaction, TransactionInstruction, type AccountMeta } from "@solana/web3.js";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { ARENA_PROGRAM_ID, DELEGATION_PROGRAM, MAGIC_CONTEXT, MAGIC_PROGRAM, Pdas, cuLimit, disc, u32, u8 } from "../src/ix.ts";
import { Rpc, httpTransport } from "../src/rpc.ts";
import { sleep } from "../src/util.ts";
export { MAP_STEMS } from "./plan.ts"; // Arena::maps order (the A6 plan and setup.ts share it)

export const ROOT = new URL("../../../", import.meta.url).pathname;
export const BASE_URL = process.env.R5_BASE_RPC ?? "http://127.0.0.1:8899";
export const ER_URL = process.env.R5_ER_RPC ?? "http://127.0.0.1:7799";
export const base = new Rpc(httpTransport(BASE_URL, 15_000), "base");
export const er = new Rpc(httpTransport(ER_URL, 15_000), "er");
export const PROGRAM = ARENA_PROGRAM_ID;
export const P = new Pdas(PROGRAM);
/** the rollup validator the set-up delegates to (local stack default; A6 devnet: R5_VALIDATOR = devnet-as) */
export const VALIDATOR = new PublicKey(process.env.R5_VALIDATOR ?? "mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev");
export const CORE = new PublicKey("CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d");
export const N = 12;
export const MARKETS = 5;
export const OP = { INIT_CHIPS: 1, FAUCET: 2, INIT_ECON: 5, OPEN_MARKETS: 6, PLACE_BET: 7, SETTLE: 8, BUY_DROP: 9, WRITE_RECEIPT: 10, MINT_REWARDS: 11 } as const;
export const ONE_RUSH = 1_000_000n;

const W = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: false, isWritable: true });
const R = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: false, isWritable: false });
const S = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: true, isWritable: false });
const SW = (pubkey: PublicKey): AccountMeta => ({ pubkey, isSigner: true, isWritable: true });
const u16 = (v: number) => { const b = Buffer.alloc(2); b.writeUInt16LE(v); return b; };
const u64 = (v: bigint | number) => { const b = Buffer.alloc(8); b.writeBigUInt64LE(BigInt(v)); return b; };
const ix = (name: string, keys: AccountMeta[], ...data: Buffer[]) => new TransactionInstruction({ programId: PROGRAM, keys, data: Buffer.concat([disc(name), ...data]) });

export const loadKp = (p: string) => Keypair.fromSecretKey(Uint8Array.from(JSON.parse(readFileSync(p, "utf8"))));
export const sha256 = (b: Uint8Array | string) => createHash("sha256").update(b).digest();

/** FNV-1a 64 (rush-core vectors::Fnv), as 16 hex chars: World::hash() of the canonical bytes. */
export function fnv64(b: Uint8Array): string {
  let h = 0xcbf29ce484222325n;
  for (let i = 0; i < b.length; i++) { h ^= BigInt(b[i]); h = (h * 0x100000001b3n) & 0xffffffffffffffffn; }
  return h.toString(16).padStart(16, "0");
}

/** packages/shared canonical JSON hash (canonical.ts; not importable under Node's type stripping: `__dirname`). */
function canonicalize(v: unknown): string {
  if (v === null || typeof v === "boolean" || typeof v === "string") return JSON.stringify(v);
  if (typeof v === "number") { if (!Number.isSafeInteger(v)) throw new Error("canonical JSON: integers only"); return JSON.stringify(v); }
  if (Array.isArray(v)) return `[${v.map(canonicalize).join(",")}]`;
  if (typeof v === "object") { const o = v as Record<string, unknown>; return `{${Object.keys(o).sort().map((k) => `${JSON.stringify(k)}:${canonicalize(o[k])}`).join(",")}}`; }
  throw new Error("canonical JSON: unsupported value");
}
export const configHash = (file: string) => sha256(canonicalize(JSON.parse(readFileSync(join(ROOT, "packages/shared/config", file), "utf8"))));

// ------------------------------------------------------------------ PDAs the bridge's Pdas lacks
const pdaOf = (seeds: (Buffer | Uint8Array)[], prog = PROGRAM) => PublicKey.findProgramAddressSync(seeds, prog)[0];
export const X = {
  market: (id: number, k: number) => pdaOf([Buffer.from("market"), Buffer.from([id]), Buffer.from([k])]),
  chips: (w: PublicKey) => pdaOf([Buffer.from("chips"), w.toBuffer()]),
  treasury: () => pdaOf([Buffer.from("treasury")]),
  assets: () => pdaOf([Buffer.from("assets")]),
  crown: (m: PublicKey) => pdaOf([Buffer.from("crown"), m.toBuffer()]),
  vault: (arena: PublicKey) => pdaOf([Buffer.from("vault"), arena.toBuffer()]),
  sealed: (arena: PublicKey) => pdaOf([Buffer.from("sealed"), arena.toBuffer()]),
  programData: () => pdaOf([PROGRAM.toBuffer()], new PublicKey("BPFLoaderUpgradeab1e11111111111111111111111")),
};

// ------------------------------------------------------------------ set-up instructions (IDL account order)
export const I = {
  initializeConfig: (admin: PublicKey, gameAuthority: PublicKey, ruleset: Buffer, mapPool: Buffer) =>
    ix("initialize_config", [SW(admin), W(P.config()), R(PROGRAM), R(X.programData()), R(SystemProgram.programId)], gameAuthority.toBuffer(), u16(1), ruleset, u16(1), mapPool),
  initArena: (auth: PublicKey, id: number, parts: number) => {
    const a = P.arena(id);
    return ix("init_arena", [SW(auth), R(P.config()), W(a), W(P.world(a)), W(P.evlog(a)), R(SystemProgram.programId)], u8(id), u8(parts));
  },
  initInput: (auth: PublicKey, id: number, slot: number) => {
    const a = P.arena(id);
    return ix("init_input", [SW(auth), R(P.config()), W(a), W(P.input(a, slot)), R(SystemProgram.programId)], u8(id), u8(slot));
  },
  uploadMapChunk: (auth: PublicKey, map: PublicKey, mapId: number, offset: number, total: number, data: Buffer) =>
    ix("upload_map_chunk", [S(auth), R(P.config()), W(map)], u8(mapId), u32(offset), u32(total), u32(data.length), data),
  sealMap: (auth: PublicKey, map: PublicKey, hash: Buffer) => ix("seal_map", [S(auth), R(P.config()), W(map)], hash),
  setArena: (auth: PublicKey, id: number, maps: PublicKey[], parts: number, slotMs: number) =>
    ix("set_arena", [S(auth), R(P.config()), W(P.arena(id))], ...maps.map((m) => m.toBuffer()), u8(parts), u8(slotMs)),
  /** kind: 0 arena, 1 world, 2 event log, 3 input (slot), 4 market (slot = k), 5 drop queue, 6 chips */
  delegateSim: (auth: PublicKey, kind: number, id: number, slot: number, pda: PublicKey) =>
    ix("delegate_sim", [SW(auth), R(P.config()), W(P.buffer(pda)), W(P.delegationRecord(pda)), W(P.delegationMetadata(pda)), W(pda), R(PROGRAM), R(DELEGATION_PROGRAM), R(SystemProgram.programId), R(VALIDATOR)], u8(kind), u8(id), u8(slot)),
  setInputLead: (auth: PublicKey, id: number, lead: number) => { const a = P.arena(id); return ix("set_input_lead", [S(auth), R(a), W(P.world(a))], u8(lead)); },
  econ: (signer: PublicKey, op: number, a: bigint | number, b: bigint | number, accs: AccountMeta[]) => ix("econ", [SW(signer), ...accs], u8(op), u64(a), u64(b)),
};

export const E = {
  initEcon: (auth: PublicKey, id: number, k: number) => {
    const a = P.arena(id);
    return I.econ(auth, OP.INIT_ECON, id, k, [R(P.config()), R(a), W(k < MARKETS ? X.market(id, k) : P.drops(a)), R(SystemProgram.programId)]);
  },
  initChips: (w: PublicKey) => I.econ(w, OP.INIT_CHIPS, 0, 0, [W(X.chips(w)), R(SystemProgram.programId)]),
  faucet: (w: PublicKey) => I.econ(w, OP.FAUCET, 0, 0, [W(X.chips(w))]),
  /** keeper econ.ts openMarkets: [arena, drop queue (w), market 0..4 (w), match (w)], game authority */
  openMarkets: (auth: PublicKey, id: number, m: PublicKey) => {
    const a = P.arena(id);
    return I.econ(auth, OP.OPEN_MARKETS, 0, 0, [R(a), W(P.drops(a)), ...Array.from({ length: MARKETS }, (_, k) => W(X.market(id, k))), W(m)]);
  },
  placeBet: (w: PublicKey, id: number, k: number, m: PublicKey, outcome: number, amount: bigint) => {
    const a = P.arena(id);
    return I.econ(w, OP.PLACE_BET, outcome, amount, [W(X.chips(w)), W(X.market(id, k)), R(m), R(a), R(P.world(a))]);
  },
  /** econ.rs op_buy_drop: [chips (w), drop queue (w), arena, world] */
  buyDrop: (w: PublicKey, id: number, kind: number) => {
    const a = P.arena(id);
    return I.econ(w, OP.BUY_DROP, kind, 0, [W(X.chips(w)), W(P.drops(a)), R(a), R(P.world(a))]);
  },
  settle: (auth: PublicKey, id: number, k: number, m: PublicKey, bettors: PublicKey[]) => I.econ(auth, OP.SETTLE, 0, 0, [W(X.market(id, k)), R(m), ...bettors.map((b) => W(X.chips(b)))]),
  writeReceipt: (auth: PublicKey, id: number, m: PublicKey, maps: PublicKey[], sealed: boolean) => {
    const a = P.arena(id);
    const accs = [W(m), R(a), R(P.world(a)), R(P.drops(a)), ...Array.from({ length: MARKETS }, (_, k) => R(X.market(id, k))), ...maps.map(R)];
    if (sealed) accs.push(R(X.sealed(a)));
    return I.econ(auth, OP.WRITE_RECEIPT, 0, 0, accs);
  },
  /** econ MINT_REWARDS on Solana: a = 13 = the Crown to the ArenaVault (W3c), [match, asset, owner, treasury, assets, core, system] */
  mintRewards: (auth: PublicKey, m: PublicKey, owner: PublicKey, what = 13) => I.econ(auth, OP.MINT_REWARDS, what, 0, [W(m), W(X.crown(m)), R(owner), W(X.treasury()), R(X.assets()), R(CORE), R(SystemProgram.programId)]),
  finalizeMatch: (auth: PublicKey, m: PublicKey) => ix("finalize_match", [SW(auth), R(P.config()), W(m), R(MAGIC_PROGRAM), W(MAGIC_CONTEXT)]),
};

// ------------------------------------------------------------------ sending (confirmed by polling, never a subscription)
export interface Sent { sig: string; err: unknown | null; ms: number }
/** Signs and sends; confirms by `getSignatureStatuses`; retries transport trouble and expired blockhashes. A program
 * error is returned (not thrown) with `err`. */
export async function send(rpc: Rpc, ixs: TransactionInstruction[], signers: Keypair[], o: { cu?: number; preflight?: boolean; timeoutMs?: number; tries?: number } = {}): Promise<Sent> {
  let last: unknown = null;
  for (let i = 0; i < (o.tries ?? 12); i++) {
    const t0 = Date.now();
    try {
      const tx = new Transaction();
      if (o.cu) tx.add(cuLimit(o.cu));
      tx.add(...ixs);
      tx.feePayer = signers[0].publicKey;
      tx.recentBlockhash = (await rpc.getLatestBlockhash(rpc === base ? "confirmed" : "processed")).blockhash;
      tx.sign(...signers);
      const sig = await rpc.sendTransaction(tx.serialize(), !(o.preflight ?? false));
      for (const until = Date.now() + (o.timeoutMs ?? 30_000); Date.now() < until; ) {
        const st = (await rpc.getSignatureStatuses([sig]).catch(() => [null]))[0];
        if (st && (rpc !== base || st.confirmationStatus === "confirmed" || st.confirmationStatus === "finalized")) return { sig, err: st.err ?? null, ms: Date.now() - t0 };
        await sleep(rpc === base ? 300 : 40);
      }
      last = "confirm timeout";
    } catch (e: any) {
      last = e?.data?.err ?? String(e?.message ?? e).slice(0, 300);
      // a preflight refusal is a program result
      if (e?.data?.err) return { sig: "", err: e.data.err, ms: Date.now() - t0 };
    }
    await sleep(500 + 300 * i);
  }
  return { sig: "", err: { Transport: String(last) }, ms: 0 };
}
export async function must(rpc: Rpc, ixs: TransactionInstruction[], signers: Keypair[], what: string, o: Parameters<typeof send>[3] = {}): Promise<string> {
  const r = await send(rpc, ixs, signers, o);
  if (r.err) throw new Error(`${what}: ${JSON.stringify(r.err)}`);
  return r.sig;
}

export async function info(rpc: Rpc, k: PublicKey, commitment = rpc === base ? "confirmed" : "processed") {
  // A6 devnet: public RPCs drop a connection now and then; transport errors are retried (5 tries), results are not
  for (let i = 0; ; i++) {
    try { return (await rpc.getMultipleAccounts([k.toBase58()], commitment)).value[0]; }
    catch (e) { if (i >= 4 || !/connect|timeout|fetch|ECONN|socket|429|5\d\d/i.test(String((e as Error)?.message ?? e))) throw e; await sleep(500 * (i + 1)); }
  }
}
export async function waitFor<T>(f: () => Promise<T | null | undefined | false>, ms: number, every = 250): Promise<T | null> {
  for (const until = Date.now() + ms; Date.now() < until; ) { const v = await f().catch(() => null); if (v) return v as T; await sleep(every); }
  return null;
}
export async function airdrop(to: PublicKey, sol: number) {
  if (process.env.R5_NET === "devnet") throw new Error("airdrop: never on devnet (A6: the owner funds the wallets)");
  const sig = await base.t("requestAirdrop", [to.toBase58(), Math.round(sol * 1e9)]);
  await waitFor(async () => { const s = (await base.getSignatureStatuses([sig]))[0]; return s && s.confirmationStatus !== "processed"; }, 30_000);
}

// ------------------------------------------------------------------ decoders (econ.rs zero-copy layouts, as tools/keeper/econ.ts)
export function decodeMarket(d: Buffer) {
  let o = 8;
  const match = new PublicKey(d.subarray(o, o + 32)); o += 64;
  const rd = () => { const v = d.readBigUInt64LE(o); o += 8; return v; };
  const pool = rd(), winningStake = rd(), paidTotal = rd(); rd();
  for (let i = 0; i < 12; i++) rd();
  o += 2;
  const [id, kind, round, status, label, nBets, nPaid, refund] = [...d.subarray(o, o + 8)]; o += 14;
  const bets = Array.from({ length: nBets }, (_, i) => { const b = o + i * 48; return { wallet: new PublicKey(d.subarray(b, b + 32)), amount: d.readBigUInt64LE(b + 32), outcome: d[b + 40], paid: d[b + 41] }; });
  return { match, pool, winningStake, paidTotal, id, kind, round, status, label, nBets, nPaid, refund, bets };
}
export function decodeDrops(d: Buffer) {
  const count = d[8 + 84];
  return { match: new PublicKey(d.subarray(40, 72)), pot: d.readBigUInt64LE(72), count, buys: Array.from({ length: Math.min(8, count) }, (_, i) => { const b = 8 + 88 + i * 40; return { by: new PublicKey(d.subarray(b, b + 32)).toBase58(), tick: d.readUInt32LE(b + 32), kind: d[b + 36] }; }) };
}
/** Match.receipt (offset 295) and the W3c extension (295 + 801): xflags bit 0 VAULT, arena at [4..36]. */
export function decodeReceipt(d: Buffer) {
  const r = 295;
  const out: any = { flags: d[r], drops: d[r + 8], dropSpent: d.readBigUInt64LE(r + 9).toString(), crown: new PublicKey(d.subarray(r + 177, r + 209)).toBase58(),
    markets: Array.from({ length: 5 }, (_, k) => { const b = r + 617 + k * 20; return { pool: d.readBigUInt64LE(b).toString(), winners: d.readUInt16LE(b + 16), status: d[b + 19] }; }) };
  const x = r + 801;
  if (d.length >= x + 36) { out.xflags = d[x + 2]; out.vault = (d[x + 2] & 1) ? X.vault(new PublicKey(d.subarray(x + 4, x + 36))).toBase58() : null; }
  return out;
}
