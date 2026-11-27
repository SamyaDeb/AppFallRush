// Batching of seat jobs (CP-04 hybrid: per-seat jobs, sent concurrently by the gateway, coalesced here per phase):
// - a phase queue (match, beat, kind) flushes at `max` items (5 commits with the separate fee payer, 12 reveals) or
//   `lingerMs` (≤ 30 ms) after its first item;
// - right before a batch is built, `settle` re-reads the chain (commit_mask / elig_mask / rings) and answers jobs that
//   are already satisfied (landed earlier, e.g. a retry after a lost response) or certainly refused, so they never
//   cost an instruction;
// - one transaction per batch (preflight on): ok → every job gets the signature; a failure with an instruction index
//   (from the simulation, or from the landed transaction) is mapped back to its job, which gets that error; every
//   other instruction is resent as its own transaction, in parallel, and gets its own result.
import type { Keypair, PublicKey, TransactionInstruction } from "@solana/web3.js";
import { parseTxErr, type TxFailure } from "./errors.ts";
import type { Lane, Outcome } from "./sender.ts";

export interface BatchItem<R> {
  key: string;
  slot: number;
  /** built when the transaction is built, with the payer of the lane that sends it (review M4: a failover between
   * add and send must not leave an instruction naming the other lane's payer) */
  ix: (payer: PublicKey) => TransactionInstruction;
  signers: Keypair[];
  resolve: (r: R) => void;
  reject: (e: unknown) => void;
}

export type Verdict<R> = { send: true } | { result: R } | { error: unknown };

export interface BatchHooks<R> {
  /** Re-reads the chain and decides per item: send, already done (result), or refused (error). */
  settle(items: BatchItem<R>[]): Promise<Verdict<R>[]>;
  /** The transaction's signature, before it is sent (write-ahead), for every job in it. */
  onSigned(items: BatchItem<R>[], sig: string): void;
  /** A landed (or simulated) failure of one job's instruction → the job's result or error. */
  onFailure(item: BatchItem<R>, f: TxFailure): Promise<Verdict<R>>;
  ok(item: BatchItem<R>, sig: string): R;
  /** Fixed instructions before the batch's (e.g. none, or a compute-budget instruction) */
  prefix?: TransactionInstruction[];
}

export interface BatchStats { batches: number; txs: number; singles: number; settledLocally: number; sizes: number[] }

export class Coalescer<R> {
  readonly max: number;
  readonly lingerMs: number;
  private q: BatchItem<R>[] = [];
  private timer: NodeJS.Timeout | null = null;
  private lane: () => Lane;
  private hooks: BatchHooks<R>;
  readonly stats: BatchStats;
  constructor(lane: () => Lane, hooks: BatchHooks<R>, max: number, lingerMs: number, stats?: BatchStats) {
    this.lane = lane; this.hooks = hooks; this.max = max; this.lingerMs = lingerMs;
    this.stats = stats ?? { batches: 0, txs: 0, singles: 0, settledLocally: 0, sizes: [] };
  }

  add(key: string, slot: number, ix: (payer: PublicKey) => TransactionInstruction, signers: Keypair[]): Promise<R> {
    return new Promise<R>((resolve, reject) => {
      this.q.push({ key, slot, ix, signers, resolve, reject });
      if (this.q.length >= this.max) this.flush();
      else if (!this.timer) this.timer = setTimeout(() => this.flush(), this.lingerMs);
    });
  }

  flush() {
    if (this.timer) { clearTimeout(this.timer); this.timer = null; }
    while (this.q.length) {
      const items = this.q.splice(0, this.max);
      this.run(items).catch((e) => items.forEach((it) => it.reject(e)));
    }
  }

  private async run(items: BatchItem<R>[]) {
    const verdicts = await this.hooks.settle(items);
    const send: BatchItem<R>[] = [];
    items.forEach((it, i) => {
      const v = verdicts[i];
      if ("send" in v) send.push(it);
      else { this.stats.settledLocally++; "result" in v ? it.resolve(v.result) : it.reject(v.error); }
    });
    if (!send.length) return;
    this.stats.batches++;
    this.stats.sizes.push(send.length);
    const out = await this.exec(send);
    if (out.ok) { send.forEach((it) => it.resolve(this.hooks.ok(it, out.sig))); return; }
    if (send.length === 1) { await this.fail(send[0], out); return; }
    // the batch failed: blame the instruction the error names, resend every other one alone, in parallel
    const f = parseTxErr(out.err);
    const pre = this.hooks.prefix?.length ?? 0;
    const blamed = f.index !== null && f.index >= pre && f.index - pre < send.length && f.custom !== null ? send[f.index - pre] : null;
    if (blamed) await this.apply(blamed, await this.hooks.onFailure(blamed, f));
    await Promise.all(send.filter((it) => it !== blamed).map(async (it) => {
      this.stats.singles++;
      const v = (await this.hooks.settle([it]))[0];
      if (!("send" in v)) { this.stats.settledLocally++; return this.apply(it, v); }
      const o = await this.exec([it]);
      if (o.ok) it.resolve(this.hooks.ok(it, o.sig));
      else await this.fail(it, o);
    }));
  }

  private async exec(items: BatchItem<R>[]): Promise<Outcome> {
    this.stats.txs++;
    const signers = items.flatMap((it) => it.signers);
    const lane = this.lane();
    return lane.exec([...(this.hooks.prefix ?? []), ...items.map((it) => it.ix(lane.payer.publicKey))], signers, (sig) => this.hooks.onSigned(items, sig), { preflight: true });
  }

  private async fail(it: BatchItem<R>, o: Outcome) {
    if (o.ok) return;
    await this.apply(it, await this.hooks.onFailure(it, parseTxErr(o.err)));
  }

  private async apply(it: BatchItem<R>, v: Verdict<R>) {
    if ("result" in v) it.resolve(v.result);
    else if ("error" in v) it.reject(v.error);
    else it.reject(new Error("internal: a failure verdict cannot be 'send'"));
  }
}
