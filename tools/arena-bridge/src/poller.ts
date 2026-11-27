// World polling (doc 17 §8, bridge-api §2.1, CP-05): one `getMultipleAccounts` per arena every 150 ms, one request
// in flight, `processed`, never an account subscription. One read brings every account the bridge decides on (Arena,
// WorldAcc, Match, DropQueue, the 12 InputBufs), all from the same slot, and feeds the slot clock (blockhash age).
// 429 / timeouts back off (doubling to 2 s) without overlapping requests.
import type { PublicKey } from "@solana/web3.js";
import { decodeArena, decodeMatch, decodeWorldAcc, type ArenaView, type MatchView, type WorldView } from "./layout.ts";
import { Rpc, RpcError } from "./rpc.ts";
import type { SlotClock } from "./sender.ts";
import { sleep } from "./util.ts";

export interface Snap {
  at: number; // ms, when the response arrived
  seq: number;
  slot: number;
  arena: ArenaView | null;
  arenaRaw: Buffer | null;
  world: WorldView | null;
  match: MatchView | null;
  matchOwner: string | null;
  drops: Buffer | null;
  inputs: (Buffer | null)[];
}

export class Poller {
  readonly rpc: Rpc;
  readonly keys: string[];
  readonly everyMs: number;
  private clock: SlotClock;
  snap: Snap | null = null;
  /** called with every snapshot (the bridge watches for an abort by anyone) */
  onSnap: ((s: Snap) => void) | null = null;
  private seq = 0;
  private run = false;
  private waiters: { minSeq: number; resolve: (s: Snap) => void; reject: (e: Error) => void }[] = [];
  private loop: Promise<void> | null = null;
  inFlight = 0;
  maxInFlight = 0;
  errors = 0;
  constructor(rpc: Rpc, clock: SlotClock, a: { arena: PublicKey; world: PublicKey; match: PublicKey; drops: PublicKey; inputs: PublicKey[] }, everyMs = 150) {
    this.rpc = rpc; this.clock = clock; this.everyMs = everyMs;
    this.keys = [a.arena, a.world, a.match, a.drops, ...a.inputs].map((k) => k.toBase58());
  }

  private closed = false;
  start() {
    if (this.run || this.closed) return;
    this.run = true;
    this.loop = (async () => {
      let backoff = 0;
      while (this.run) {
        const t0 = Date.now();
        try {
          await this.once();
          backoff = 0;
        } catch (e) {
          this.errors++;
          if (!(e instanceof RpcError)) throw e;
          backoff = Math.min(2_000, backoff ? backoff * 2 : 150);
        }
        const wait = Math.max(this.everyMs, backoff) - (Date.now() - t0);
        if (wait > 0) await sleep(wait);
      }
    })();
  }
  /** Stops polling (`close`: for good, the process is going away; pending reads are rejected). */
  async stop(close = false) {
    this.run = false;
    if (close) { this.closed = true; for (const w of this.waiters.splice(0)) w.reject(new Error("poller closed")); }
    await this.loop;
  }

  /** One read (exactly one request in flight: callers go through the loop, never call this concurrently). */
  private async once() {
    this.inFlight++;
    this.maxInFlight = Math.max(this.maxInFlight, this.inFlight);
    try {
      const r = await this.rpc.getMultipleAccounts(this.keys, "processed");
      this.clock.see(r.slot);
      const [a, w, m, d, ...ins] = r.value;
      const s: Snap = {
        at: Date.now(), seq: ++this.seq, slot: r.slot,
        arena: a ? decodeArena(a.data) : null, arenaRaw: a ? a.data : null,
        world: w ? decodeWorldAcc(w.data) : null,
        match: m && m.data.length > 300 ? decodeMatch(m.data) : null, matchOwner: m ? m.owner : null,
        drops: d ? d.data : null,
        inputs: ins.map((x) => (x ? x.data : null)),
      };
      this.snap = s;
      try { this.onSnap?.(s); } catch { /* never breaks polling */ }
      const ready = this.waiters.filter((x) => s.seq >= x.minSeq);
      this.waiters = this.waiters.filter((x) => s.seq < x.minSeq);
      for (const x of ready) x.resolve(s);
    } finally { this.inFlight--; }
  }

  /** A snapshot read after this call (the next poll), so decisions never use a state older than the request. */
  fresh(): Promise<Snap> {
    if (this.closed) return Promise.reject(new Error("poller closed"));
    this.start();
    return new Promise((resolve, reject) => this.waiters.push({ minSeq: this.seq + 1 + (this.inFlight ? 1 : 0), resolve, reject }));
  }

  /** Polls until `pred` holds (or `timeoutMs`, then null). */
  async until(pred: (s: Snap) => boolean, timeoutMs: number): Promise<Snap | null> {
    const t0 = Date.now();
    for (;;) {
      const s = await Promise.race([this.fresh(), sleep(Math.max(1, timeoutMs - (Date.now() - t0))).then(() => null)]);
      if (s && pred(s)) return s;
      if (Date.now() - t0 >= timeoutMs) return null;
    }
  }
}
