// Transaction senders ("lanes"). Two lanes in the one bridge process (CP-05: "2 senders" = 2 lanes), each with its
// own fee payer and RPC endpoint:
//   crank lane    : fire-and-forget cranks; the landing results are sampled by the crank loop (ladder, stuck verdict);
//   decision lane : commits / reveals / advance / lifecycle, each confirmed, with preflight (a refused instruction's
//                   index comes back from the simulation, before anything lands).
// Blockhash: refreshed by **slot age** (the slot clock is fed by the 150 ms World polls and every blockhash fetch), never
// by a fixed timer. A signed transaction's signature goes to the write-ahead log before it is sent (`onSigned`); it is
// resent unchanged until it lands or its blockhash is too old, then re-signed. Transport trouble (timeouts, 429, 5xx,
// an expired blockhash) never ends an attempt as a program result.
// Adapted from tools/keeper/lib.ts (sendEr / waitSig) and tools/arena-w3/run-gated.ts (crank sends).
import { Keypair, Transaction, type TransactionInstruction } from "@solana/web3.js";
import bs58 from "bs58";
import { Rpc, RpcError } from "./rpc.ts";
import { sleep } from "./util.ts";

export class SlotClock {
  slot = 0;
  at = 0;
  see(slot: number) { if (slot > this.slot) { this.slot = slot; this.at = Date.now(); } }
}

export interface LaneOpts {
  /** refresh the blockhash when it is this many slots behind the slot clock (ER blockhashes live 150 slots) */
  maxAgeSlots: number;
  /** a blockhash older than this is dead: re-sign */
  deadAgeSlots: number;
  confirmPollMs: number;
  resendMs: number;
  /** give up (Transport) after this long without any outcome; never a reason to re-sign */
  confirmMs: number;
  /** before a preflight refusal is trusted, earlier signatures of the job get this long to show a late status */
  prevSettleMs: number;
  /** refresh the blockhash after this many signatures with it (the crank lane: one per budget variant, so no two
   * cranks are byte-identical) */
  maxUses: number;
}
export const LANE_DEFAULTS: LaneOpts = { maxAgeSlots: 60, deadAgeSlots: 140, confirmPollMs: 40, resendMs: 400, confirmMs: 120_000, prevSettleMs: 2_000, maxUses: Infinity };

export type Outcome =
  | { ok: true; sig: string }
  | { ok: false; sig: string; err: unknown; preflight: boolean }
  | { ok: false; sig: ""; err: { Transport: string }; preflight: false };

export class Lane {
  readonly name: string;
  readonly rpc: Rpc;
  readonly payer: Keypair;
  readonly clock: SlotClock;
  readonly o: LaneOpts;
  private bh: { blockhash: string; slot: number } | null = null;
  private bhFetch: Promise<void> | null = null;
  private uses = 0;
  fails = 0; sent = 0; landed = 0; resent = 0; resigned = 0; bhRefresh = 0;
  constructor(name: string, rpc: Rpc, payer: Keypair, clock: SlotClock, o: Partial<LaneOpts> = {}) {
    this.name = name; this.rpc = rpc; this.payer = payer; this.clock = clock; this.o = { ...LANE_DEFAULTS, ...o };
  }
  get down() { return this.fails >= 5; }

  private refresh(): Promise<void> {
    if (!this.bhFetch) {
      this.bhFetch = (async () => {
        for (let i = 0; ; i++) {
          try {
            const r = await this.rpc.getLatestBlockhash("processed");
            this.bh = { blockhash: r.blockhash, slot: r.slot };
            this.clock.see(r.slot);
            this.bhRefresh++;
            return;
          } catch (e) {
            if (!(e instanceof RpcError) || i > 40) throw e;
            this.fails++;
            await sleep(Math.min(2_000, 50 * 2 ** Math.min(i, 5)));
          }
        }
      })().finally(() => { this.bhFetch = null; });
    }
    return this.bhFetch;
  }
  /** Age of the current blockhash in slots (Infinity = none). */
  age() { return this.bh ? this.clock.slot - this.bh.slot : Infinity; }
  /** A blockhash young enough to land: refreshed once it is `maxAgeSlots` behind the slot clock. */
  async blockhash(): Promise<string> {
    this.clock.see(this.rpc.slotSeen);
    if (!this.bh || this.age() >= this.o.maxAgeSlots || this.uses >= this.o.maxUses) { const old = this.bh?.blockhash; await this.refresh(); if (this.bh!.blockhash !== old) this.uses = 0; }
    // a refresh inside the same slot returns the same hash: wait for the next slot rather than repeat a signature
    while (this.uses >= this.o.maxUses) { await sleep(5); const old = this.bh!.blockhash; this.bhFetch = null; await this.refresh(); if (this.bh!.blockhash !== old) this.uses = 0; }
    return this.bh!.blockhash;
  }
  invalidate() { this.bh = null; this.uses = 0; }

  async sign(ixs: TransactionInstruction[], signers: Keypair[]): Promise<{ sig: string; raw: Buffer; bhSlot: number }> {
    const tx = new Transaction().add(...ixs);
    tx.feePayer = this.payer.publicKey;
    tx.recentBlockhash = await this.blockhash();
    this.uses++;
    const bhSlot = this.bh!.slot;
    const seen = new Set([this.payer.publicKey.toBase58()]);
    tx.sign(this.payer, ...signers.filter((s) => { const k = s.publicKey.toBase58(); if (seen.has(k)) return false; seen.add(k); return true; }));
    return { sig: bs58.encode(tx.signature!), raw: tx.serialize(), bhSlot };
  }

  /** Fire and forget (cranks). Returns the signature; errors only count against the lane's health. */
  async fire(ixs: TransactionInstruction[]): Promise<string> {
    const { sig, raw } = await this.sign(ixs, []);
    this.sent++;
    this.rpc.sendTransaction(raw, true).then(() => { this.fails = 0; }).catch((e) => {
      if (e instanceof RpcError && /Blockhash/i.test(e.message)) this.invalidate();
      else if (e instanceof RpcError && e.transient) this.fails++;
    });
    return sig;
  }

  /** Sign → `onSigned(sig)` (write-ahead) → send → confirm. With `preflight`, a program error comes back from the
   * simulation (`preflight: true`, nothing landed) — but only after every earlier signature of this job was checked:
   * a re-signed job whose first signature landed late returns that signature (review H1), never the refusal its
   * re-signed copy gets. A job is re-signed only when its blockhash is dead (`deadAgeSlots` behind the slot clock);
   * after `confirmMs` without any outcome it ends as Transport (no re-sign). */
  async exec(ixs: TransactionInstruction[], signers: Keypair[], onSigned: (sig: string) => void, o: { preflight?: boolean; maxResign?: number } = {}): Promise<Outcome> {
    const maxResign = o.maxResign ?? 8;
    const sigs: string[] = [];
    const t0 = Date.now();
    const statusOf = async (list: string[]) => {
      const st = await this.rpc.getSignatureStatuses(list);
      const i = st.findIndex((x) => x && !x.err);
      if (i >= 0) return { ok: true as const, sig: list[i] };
      const j = st.findIndex((x) => x);
      return j >= 0 ? { ok: false as const, sig: list[j], err: st[j]!.err, preflight: false as const } : null;
    };
    /** earlier signatures: wait up to prevSettleMs for a late status before trusting a refusal */
    const settlePrev = async (): Promise<Outcome | null> => {
      const prev = sigs.slice(0, -1);
      if (!prev.length) return null;
      for (const until = Date.now() + this.o.prevSettleMs; ;) {
        try { const h = await statusOf(prev); if (h) return h; } catch (e) { if (!(e instanceof RpcError)) throw e; }
        if (Date.now() >= until) return null;
        await sleep(this.o.confirmPollMs);
      }
    };
    for (let resign = 0; resign <= maxResign; resign++) {
      const { sig, raw, bhSlot } = await this.sign(ixs, signers);
      onSigned(sig);
      sigs.push(sig);
      let lastSend = 0, backoff = 0, first = true;
      for (;;) {
        const now = Date.now();
        if (now - lastSend >= this.o.resendMs + backoff) {
          lastSend = now;
          try {
            await this.rpc.sendTransaction(raw, !(o.preflight && first));
            this.sent++; this.fails = 0; backoff = 0;
            if (!first) this.resent++;
            first = false;
          } catch (e) {
            if (!(e instanceof RpcError)) throw e;
            const pre = (e.data as any)?.err;
            if (pre !== undefined && pre !== null && !/Blockhash|AlreadyProcessed/i.test(JSON.stringify(pre))) {
              const late = await settlePrev();
              if (late) { this.landed++; return late; }
              return { ok: false, sig, err: pre, preflight: true };
            }
            if (/Blockhash/i.test(e.message) || /Blockhash/i.test(JSON.stringify(pre ?? ""))) { this.invalidate(); break; }
            if (/already been processed|AlreadyProcessed/i.test(e.message)) first = false;
            else if (e.transient) { this.fails++; backoff = Math.min(4_000, (backoff || 100) * 2); }
            else first = false; // another rejection: look at the status
          }
        }
        try {
          const h = await statusOf(sigs);
          if (h) { this.landed++; return h; }
        } catch (e) { if (e instanceof RpcError && e.transient) this.fails++; else if (!(e instanceof RpcError)) throw e; }
        this.clock.see(this.rpc.slotSeen);
        if (this.clock.slot - bhSlot > this.o.deadAgeSlots) { this.invalidate(); break; }
        if (Date.now() - t0 > this.o.confirmMs) return { ok: false, sig: "", err: { Transport: `no outcome in ${this.o.confirmMs} ms` }, preflight: false };
        await sleep(this.o.confirmPollMs);
      }
      this.resigned++;
    }
    return { ok: false, sig: "", err: { Transport: "not confirmed after re-signing" }, preflight: false };
  }
}

/** The lanes; a lane with repeated transport failures hands its traffic to its pair (failover). crank / decide pair
 * with each other; the authority lanes (fee payer = the arena authority, R5 B1) pair on the two rollup endpoints
 * (decision RPC / crank RPC), since only an authority-paid transaction can take the authority writable. */
export class Lanes {
  readonly crank: Lane;
  readonly decide: Lane;
  readonly auth: Lane | null;
  readonly authCrank: Lane | null;
  constructor(crank: Lane, decide: Lane, auth: Lane | null = null, authCrank: Lane | null = null) { this.crank = crank; this.decide = decide; this.auth = auth; this.authCrank = authCrank; }
  for(kind: "crank" | "decide" | "auth"): Lane {
    if (kind === "auth") {
      if (!this.auth) throw new Error("no authority lane");
      return this.auth.down && this.authCrank && !this.authCrank.down ? this.authCrank : this.auth;
    }
    const [a, b] = kind === "crank" ? [this.crank, this.decide] : [this.decide, this.crank];
    return a.down && !b.down ? b : a;
  }
  all(): Lane[] { return [this.crank, this.decide, this.auth, this.authCrank].filter((l): l is Lane => !!l); }
  stats() { return this.all().map((l) => ({ lane: l.name, sent: l.sent, landed: l.landed, resent: l.resent, resigned: l.resigned, fails: l.fails, bhRefresh: l.bhRefresh })); }
}
