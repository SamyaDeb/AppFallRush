// R5 `--kill mid-beat` (A4 §9.6 item 3): a pass-through HTTP proxy between the gateway and the bridge that can hold
// some seats' commit jobs of one beat.
//
// Why: the gateway sends a beat's commits all at once when its decision window closes (services/arena-gateway
// src/beat.rs `decide`: join_all over every eligible seat), and the bridge lands them within one or two slots, so the
// chain's commit mask goes 0 → full with no partial state the driver can see (the first killmid gate run, d0370c7:
// mask 0 at every try, no kill). Holding back part of the seats' acts at the gateway does not help either: the gateway
// waits for them (or the window) and still commits everything together.
//
// With the proxy armed for (beat, held slots), `POST /v1/matches/{m}/commit` jobs of a held slot for that beat are
// parked; everything else passes through. The first group's commits land, the chain shows a partial mask of exactly
// that beat, the driver SIGKILLs the bridge, restarts it, and `release()` forwards the parked jobs to the restarted
// bridge: commits in flight across the kill (the gateway's HTTP client waits up to 20 s per attempt and retries).
import { createServer, request, type IncomingMessage, type Server, type ServerResponse } from "node:http";

export interface Hold { beat: number; held: Set<number> }

/** Whether a request is a commit job of a held slot of the armed beat (pure). */
export function isHeldCommit(method: string | undefined, url: string | undefined, body: Buffer, hold: Hold | null): boolean {
  if (!hold || method !== "POST" || !/^\/v1\/matches\/[^/]+\/commit\/?(\?|$)/.test(url ?? "")) return false;
  try {
    const v = JSON.parse(body.toString() || "{}");
    return Number(v.beat) === hold.beat && hold.held.has(Number(v.slot));
  } catch { return false; }
}

export class CommitHoldProxy {
  private server: Server | null = null;
  private hold: Hold | null = null;
  private parked: (() => void)[] = [];
  /** commit jobs of held slots parked so far (tests, the run record) */
  heldCount = 0;
  forwarded = 0;
  private readonly upstream: { host: string; port: number };
  constructor(upstream: { host: string; port: number }) { this.upstream = upstream; }

  async listen(port: number, host = "127.0.0.1"): Promise<number> {
    this.server = createServer((rq, rs) => this.handle(rq, rs));
    await new Promise<void>((r) => this.server!.listen(port, host, () => r()));
    const a = this.server.address();
    return typeof a === "object" && a ? a.port : port;
  }
  async close() { this.release(); await new Promise<void>((r) => (this.server ? this.server.close(() => r()) : r())); }

  /** Park the commit jobs of `held` slots for `beat` from now on. */
  arm(beat: number, held: number[]) { this.hold = { beat, held: new Set(held) }; }
  /** Stop holding and forward every parked job (to whatever bridge listens upstream now). */
  release() { this.hold = null; const p = this.parked; this.parked = []; for (const f of p) f(); }

  private handle(rq: IncomingMessage, rs: ServerResponse) {
    const chunks: Buffer[] = [];
    rq.on("data", (d) => chunks.push(d));
    rq.on("end", () => {
      const body = Buffer.concat(chunks);
      const go = () => this.forward(rq, body, rs);
      if (isHeldCommit(rq.method, rq.url, body, this.hold)) { this.heldCount++; this.parked.push(go); } else go();
    });
  }
  private forward(rq: IncomingMessage, body: Buffer, rs: ServerResponse) {
    this.forwarded++;
    const up = request({ host: this.upstream.host, port: this.upstream.port, method: rq.method, path: rq.url, headers: { ...rq.headers, host: `${this.upstream.host}:${this.upstream.port}` } }, (r) => {
      rs.writeHead(r.statusCode ?? 502, r.headers);
      r.pipe(rs);
    });
    // the bridge is down (killed / restarting): a transport failure the gateway retries
    up.on("error", () => { if (!rs.headersSent) { rs.writeHead(502, { "content-type": "application/json" }); rs.end(JSON.stringify({ error: { name: "Transport", message: "bridge unreachable (r5 proxy)" } })); } });
    up.end(body);
  }
}
