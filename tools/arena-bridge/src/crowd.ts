// Track F in the bridge: the crowd markets and Chaos Drops of an Arena match (docs/arena/interfaces/markets.md §9).
// - `open`: econ OPEN_MARKETS once per match, before the start (Qualify(1) is open only before it), so MATCH_ECON is set
//   and the DropQueue points at the match;
// - `observeDrops`: every DropQueue purchase of the match → a `DropBought` event (BeatAdvanced.drop_cut says which beat
//   takes it in);
// - `settle`: from chain results only: every market of the match settled + paid (Aborted = every stake refunded; the
//   harden early-end Qualify rule; no winner = refund), then the receipt; true when the Match may be finalized;
// - `afterFinal`: the long-lived econ accounts committed through the fee vault (p6 COMMIT_ECON a = 1, one per tx), the
//   DropQueue topped up first when its runway is short; every signature listed per match (`EconCommitted`).
// Everything re-reads the chain first, so a resumed bridge continues where it stopped.
import type { Bridge, MatchCtx } from "./bridge.ts";
import { transport } from "./errors.ts";
import { cuLimit } from "./ix.ts";
import { DQ, EconIx, MARKETS, MATCH_ECON, MSTATUS, RECEIPT_FLAGS, RFLAG_WRITTEN, decodeDropQueue, decodeMarket, dropqTopup, lamportsDelegatedTransferIx, newDrops, rentExempt, settleBatches, type MarketView } from "./markets.ts";
import type { Snap } from "./poller.ts";
import { withRetry, type Rpc } from "./rpc.ts";
import { b58, sleep } from "./util.ts";

export class Crowd {
  readonly b: Bridge;
  readonly ix: EconIx;
  constructor(b: Bridge) { this.b = b; this.ix = new EconIx(b.pdas); }

  /** arena id → the previous match's econ commits still running (the next open_markets waits for them, review M6) */
  readonly pending = new Map<number, { mb: string; p: Promise<void> }>();
  /** WAL key → when its signatures were first seen without a status (top-up re-send guard, review M7) */
  private unknownSince = new Map<string, number>();

  private auth() { return this.b.d.authority.publicKey; }
  /** The landed (no error) signature of lifecycle step `what` from the WAL, "unknown" when one has no status yet. */
  private async landed(c: MatchCtx, what: string, rpc: Rpc): Promise<string | "unknown" | null> {
    const sigs = (this.b.d.wal.jobs.get(`life:${c.mb}:${what}`)?.sigs ?? []).map((x) => x.sig);
    if (!sigs.length) return null;
    const st = await withRetry(() => rpc.getSignatureStatuses(sigs));
    const ok = st.findIndex((x) => x && !x.err);
    if (ok >= 0) return sigs[ok];
    return st.some((x) => !x) ? "unknown" : null;
  }
  /** Every settle signature of the match in the WAL (also those of a run before a restart, review L13). */
  private settleSigs(c: MatchCtx): string[] {
    const pre = `life:${c.mb}:settle:`;
    return [...this.b.d.wal.jobs.entries()].filter(([k]) => k.startsWith(pre)).flatMap(([, j]) => j.sigs.map((x) => x.sig));
  }
  private async marketViews(c: MatchCtx): Promise<(MarketView | null)[]> {
    const r = await withRetry(() => this.b.d.er.getMultipleAccounts(this.ix.e.markets(c.keys.id).map((k) => k.toBase58())));
    return r.value.map((a) => (a && a.data.length >= 216 ? decodeMarket(a.data) : null));
  }

  /** OPEN_MARKETS for this match (idempotent: done when the Match has MATCH_ECON and the DropQueue points at it). */
  async open(c: MatchCtx): Promise<string | null> {
    const s = await c.poller.fresh();
    if (!s.arena || b58(s.arena.matchAccount) !== c.mb || !s.match) return null;
    if (!s.drops) throw transport(`arena ${c.keys.id}: no DropQueue on the rollup: init_econ + delegate its 5 Markets and DropQueue first (markets.md §9.1)`);
    const dq = decodeDropQueue(s.drops);
    if (s.match.flags & MATCH_ECON && dq.match === c.mb) return null;
    // review M6: the previous match's fee-vault commits must land before open_markets resets these accounts. The WAL
    // decides (any other match of this arena with econPending and no econDone), not the in-memory loop map: a loop
    // that ended because the bridge stopped, or one not started yet after a restart, still holds the arena.
    // a record of another chain or one whose econ step was abandoned (its Match does not exist any more) holds nothing
    const owing = () => [...this.b.d.wal.matches.values()].filter((r) => r.m !== c.mb && Number(r.arenaId) === c.keys.id && r.econPending && !r.econDone && !r.econAbandoned && !this.b.otherChain(r)).map((r) => String(r.m));
    if (owing().length) {
      const running = owing().map((mb) => this.pending.get(c.keys.id)?.mb === mb ? this.pending.get(c.keys.id)!.p : null).filter((p): p is Promise<void> => !!p);
      if (running.length) await Promise.race([Promise.all(running), sleep(20_000)]);
      const left = owing();
      if (left.length) throw transport(`arena ${c.keys.id}: the econ commits of ${left.join(", ")} are not done: retry`);
    }
    if (!["created", "dealing", "dealt"].includes(s.match.status)) { this.b.d.log("ALERT_markets_not_opened", { m: c.mb, status: s.match.status }); return null; }
    const tx = await this.b.decide(c, "open_markets", [this.ix.openMarkets(this.auth(), c.keys, c.m)]);
    this.b.d.events.push(c.mb, { kind: "MarketsOpened", m: this.b.wm(c), tx, markets: this.ix.e.markets(c.keys.id).map((k) => k.toBase58()), drop_queue: c.keys.drops.toBase58() });
    return tx;
  }

  /** Purchases of this match not reported yet → `DropBought` (from the poller's DropQueue read; never throws). */
  observeDrops(c: MatchCtx, s: Snap) {
    if (!s.drops || s.drops.length < DQ.LEN) return;
    const found = newDrops(decodeDropQueue(s.drops), c.mb, c.dropsSeen);
    if (!found.length) return;
    for (const { index, buy } of found) this.b.d.events.push(c.mb, { kind: "DropBought", m: this.b.wm(c), index, kind_id: buy.kind, by: buy.by, tick: buy.tick, beat_seen: s.arena?.beat ?? null });
    c.dropsSeen = found[found.length - 1].index + 1;
    this.b.d.wal.match(c.mb, { dropsSeen: c.dropsSeen });
  }

  /** Settle + pay every market of the match, then write the receipt. True = the Match may be finalized. Throws on a
   * transport / program failure (the caller retries); false = blocked for a reason a retry cannot fix (P6 sealed
   * commits pending: not driven by the bridge). */
  async settle(c: MatchCtx): Promise<boolean> {
    const auth = this.auth();
    let views = await this.marketViews(c);
    for (let round = 0; round < 12; round++) {
      let todo = false;
      for (let k = 0; k < MARKETS; k++) {
        const v = views[k];
        const batches = v ? settleBatches(v, c.mb) : null;
        if (!v || !batches) continue;
        if (v.sealed === 1) { this.b.d.log("ALERT_sealed_pending", { m: c.mb, k }); return false; }
        todo = true;
        for (let i = 0; i < batches.length; i++) await this.b.decide(c, `settle:${k}:${round}:${i}`, [cuLimit(400_000), this.ix.settle(auth, c.keys, k, c.m, batches[i])]);
      }
      if (!todo) break;
      views = await this.marketViews(c);
    }
    const open = views.filter((v) => v && v.match === c.mb && v.status !== MSTATUS.PAID);
    if (open.length) throw new Error(`markets not paid yet: ${open.map((v) => v!.kind).join(",")}`);
    if (!c.marketsSettledEmitted) {
      c.marketsSettledEmitted = true;
      this.b.d.wal.match(c.mb, { marketsSettledEmitted: true });
      this.b.d.events.push(c.mb, {
        kind: "MarketsSettled", m: this.b.wm(c), txs: this.settleSigs(c),
        markets: views.map((v, k) => (v && v.match === c.mb ? { k, status: v.status, label: v.label, refund: v.refund, winners: v.winners, pool: v.pool.toString(), winning_stake: v.winningStake.toString(), bets: v.nBets } : { k, status: null })),
      });
    }
    // the receipt (P5 0.5; W3c: a Completed GATED match cannot finalize without it). Optional for an Aborted match:
    // tried once, a refusal is logged (finalize does not need it).
    const mi = (await withRetry(() => this.b.d.er.getMultipleAccounts([c.mb]))).value[0];
    if (!mi) throw transport("the Match is not on the rollup");
    const status = mi.data[26];
    if (!(mi.data[RECEIPT_FLAGS] & RFLAG_WRITTEN) && (status === 5 || status === 6)) {
      try { await this.b.decide(c, "write_receipt", [cuLimit(400_000), this.ix.writeReceipt(auth, c.keys, c.m)]); }
      catch (e) { if (status === 5) throw e; this.b.d.log("receipt_skipped", { m: c.mb, why: String((e as Error).message).slice(0, 160) }); }
    }
    return true;
  }

  /** Starts the econ commits of a finished match in the background (review M6: a WAL'd step, `econPending` until
   * `econDone`, resumed after a restart, retried until done; the arena's next open_markets waits for it). */
  startEcon(c: MatchCtx) {
    if (!this.b.cfg.markets || !this.b.cfg.econCommit || this.b.stopped) return;
    const cur = this.pending.get(c.keys.id);
    if (cur?.mb === c.mb) return;
    const p = this.econLoop(c).catch((e) => this.b.d.log("econ_error", { m: c.mb, err: String(e?.message ?? e).slice(0, 200) })).finally(() => { if (this.pending.get(c.keys.id)?.mb === c.mb) this.pending.delete(c.keys.id); });
    this.pending.set(c.keys.id, { mb: c.mb, p });
  }
  private async econLoop(c: MatchCtx) {
    for (let i = 0; !this.b.stopped; i++) {
      try { await this.afterFinal(c); this.b.d.wal.match(c.mb, { econDone: true }); return; }
      catch (e) {
        // not resumable: the Match exists neither on Solana nor on the rollup (a legacy record of a reset chain)
        // (confirmed reads, twice, `econAbandonConfirmMs` apart: one transient null read never abandons)
        if (await this.goneEverywhere(c) && (await sleep(this.b.cfg.econAbandonConfirmMs), !this.b.stopped && await this.goneEverywhere(c))) {
          this.b.d.wal.match(c.mb, { econAbandoned: "no_match_account" });
          this.b.alert("econ_abandoned", { m: c.mb, why: "the Match account exists nowhere (another chain?): econ commits abandoned, the arena is not held" });
          return;
        }
        this.b.d.log(i >= 5 ? "ALERT_commit_econ_retry" : "commit_econ_retry", { m: c.mb, attempt: i + 1, err: String((e as Error)?.message ?? e).slice(0, 200) });
        await sleep(Math.min(10_000, 250 * 2 ** Math.min(i, 6)));
      }
    }
  }

  /** The Match account is absent on Solana and on the rollup (confirmed reads; a read failure is "not gone"). */
  private async goneEverywhere(c: MatchCtx): Promise<boolean> {
    try {
      const [bm, em] = await Promise.all([withRetry(() => this.b.d.base.getMultipleAccounts([c.mb], "confirmed")), withRetry(() => this.b.d.er.getMultipleAccounts([c.mb], "confirmed"))]);
      return !bm.value[0] && !em.value[0];
    } catch { return false; }
  }
  /** ALERT_dropq_runway: the DropQueue holds less than its rent + 6M lamports (about two matches of commit fees). */
  private async runwayCheck(c: MatchCtx, d?: { lamports: number; data: Uint8Array } | null, payerLamports?: number | null) {
    if (d === undefined) d = (await withRetry(() => this.b.d.er.getMultipleAccounts([c.keys.drops.toBase58()]))).value[0];
    const rent = rentExempt(d?.data.length ?? DQ.LEN);
    if (!d || d.lamports < rent + 6_000_000) this.b.alert("dropq_runway", { m: c.mb, dq: d?.lamports ?? null, payer: payerLamports ?? null });
  }

  /** One pass: the DropQueue top-up (when its runway is short), then the fee-vault commits of the 5 Markets + the
   * DropQueue, one per transaction. Every step checks the WAL first: a landed step is not sent again; a top-up whose
   * signature has no status yet is not re-sent for 90 s (it may still land; review M7). Throws to be retried. */
  async afterFinal(c: MatchCtx) {
    const accounts = [...this.ix.e.markets(c.keys.id), c.keys.drops];
    let topup = "";
    const rec = this.b.d.wal.matches.get(c.mb);
    if (this.b.cfg.topup && rec?.topupSkipped) await this.runwayCheck(c); // skipped: the runway still alerts
    else if (this.b.cfg.topup) {
      const prev = await this.landed(c, "dropq_topup", this.b.d.base);
      if (prev === "unknown") {
        const k = `${c.mb}:topup`, t = this.unknownSince.get(k) ?? Date.now();
        this.unknownSince.set(k, t);
        if (Date.now() - t < 90_000) throw new Error("the top-up has no status yet");
      }
      if (prev && prev !== "unknown") topup = prev;
      else {
        const payer = this.b.d.baseLane.payer.publicKey;
        const [dq, pa] = await Promise.all([withRetry(() => this.b.d.er.getMultipleAccounts([c.keys.drops.toBase58()])), withRetry(() => this.b.d.base.getMultipleAccounts([payer.toBase58()]))]);
        const d = dq.value[0];
        // rent on the account's real data length (as tools/keeper/daemon.ts), never a constant
        const rent = rentExempt(d?.data.length ?? DQ.LEN);
        const want = dropqTopup(d?.lamports ?? 0, rent, pa.value[0]?.lamports ?? 0);
        // W5 R-9: the top-up is an optimisation (the DropQueue's runway); a top-up that keeps failing (e.g. the ephemeral
        // SPL token's rent pool unfunded: Custom 1) is skipped after `topupAttempts` with one alert, the commits go on
        if (want > 0) {
          try { topup = await this.b.decide(c, "dropq_topup", [lamportsDelegatedTransferIx(payer, c.keys.drops, BigInt(want))], [], this.b.d.baseLane); }
          catch (e) {
            // only a deterministic program result counts (InstructionError); transport / RPC trouble is just retried
            if (!(e as any)?.outcome?.err?.InstructionError) throw e;
            const n = Number(this.b.d.wal.matches.get(c.mb)?.topupFails ?? 0) + 1;
            this.b.d.wal.match(c.mb, { topupFails: n });
            if (n < this.b.cfg.topupAttempts) throw e;
            this.b.d.wal.match(c.mb, { topupSkipped: true });
            this.b.alert("dropq_topup_failed", { m: c.mb, attempts: n, err: String((e as Error)?.message ?? e).slice(0, 160), why: "DropQueue top-up skipped; the econ commits go on (W5 R-9: fund the ephemeral SPL token rent pool)" });
            await this.runwayCheck(c, d, pa.value[0]?.lamports ?? null);
          }
        }
        else await this.runwayCheck(c, d, pa.value[0]?.lamports ?? null);
      }
    }
    const txs: string[] = [];
    for (let i = 0; i < accounts.length; i++) {
      const prev = await this.landed(c, `commit_econ:${i}`, this.b.d.er);
      // a commit whose status is unknown is sent again: a second fee-vault commit is harmless (no cap on this path)
      txs.push(prev && prev !== "unknown" ? prev : await this.b.decide(c, `commit_econ:${i}`, [cuLimit(200_000), this.ix.commitEcon(this.auth(), c.keys, [accounts[i]], this.b.cfg.validator)]));
    }
    this.b.d.events.push(c.mb, { kind: "EconCommitted", m: this.b.wm(c), txs, topup, accounts: accounts.map((k) => k.toBase58()) });
    this.b.d.wal.match(c.mb, { econCommitted: txs.join(","), topup });
  }
}
