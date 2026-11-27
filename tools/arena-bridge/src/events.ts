// Events to the gateway (bridge-api §4: `POST {gateway}/internal/v1/chain-events`, Bearer token, retried). Every event
// first goes to the durable outbox in the job log, then is pushed in order; 2xx = acknowledged (removed from the
// outbox); 422 (the gateway does not know the shape, e.g. a v1.1 gateway and the v1.2 `Aborted`) = dropped with a log
// line, never retried forever; anything else is retried with backoff. A restart re-pushes what was not acknowledged.
import type { Wal } from "./wal.ts";
import { sleep, type Logger } from "./util.ts";

export interface EventSink { push(m: string, ev: Record<string, unknown>): void }

export class Pusher implements EventSink {
  private wal: Wal;
  private url: string | null;
  private token: string;
  private log: Logger;
  private wake: (() => void) | null = null;
  private run = true;
  private loop: Promise<void>;
  /** every event pushed (tests) */
  readonly sent: Record<string, unknown>[] = [];
  dropped = 0;
  constructor(wal: Wal, url: string | null, token: string, log: Logger) {
    this.wal = wal; this.url = url ? url.replace(/\/$/, "") : null; this.token = token; this.log = log;
    this.loop = this.pump();
  }
  push(m: string, ev: Record<string, unknown>) {
    this.wal.event(m, ev);
    this.wake?.();
  }
  private async pump() {
    let backoff = 0;
    while (this.run) {
      const next = [...this.wal.outbox.values()].sort((a, b) => a.id - b.id)[0];
      if (!next) { await new Promise<void>((r) => { this.wake = r; setTimeout(r, 1_000); }); this.wake = null; continue; }
      if (!this.url) { this.sent.push(next.ev); this.wal.ack(next.id); continue; }
      let st = 0;
      try {
        const r = await fetch(`${this.url}/internal/v1/chain-events`, { method: "POST", headers: { "content-type": "application/json", authorization: `Bearer ${this.token}` }, body: JSON.stringify(next.ev), signal: AbortSignal.timeout(5_000) });
        st = r.status;
      } catch { st = 0; }
      if (st >= 200 && st < 300) { this.sent.push(next.ev); this.wal.ack(next.id); backoff = 0; continue; }
      if (st === 422) { this.dropped++; this.log("event_refused", { kind: next.ev.kind, m: next.m, status: st }); this.wal.ack(next.id); continue; }
      if (st === 401) this.log("event_unauthorized", { kind: next.ev.kind });
      backoff = Math.min(5_000, backoff ? backoff * 2 : 100);
      await sleep(backoff);
    }
  }
  async stop() { this.run = false; this.wake?.(); await this.loop; }
}
