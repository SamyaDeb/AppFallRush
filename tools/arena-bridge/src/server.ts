// HTTP job server: services/arena-gateway/schema/bridge-api.md v1.1 (§1 transport, §2 jobs, §3 idempotency).
//   POST /v1/matches                     create (held up to createHoldMs, then 503; the retry with the same key joins)
//   POST /v1/matches/{m}/commit|reveal|advance
//   GET  /v1/matches/{m}/deadline|gate?beat=&wait_ms=   GET /v1/matches/{m}/world   GET /healthz (no auth, no data)
// Idempotency (§3): a stored 200 is returned for any later request with its key; a running job is joined; refusals
// (409) are never stored. Auth: Bearer token, constant-time compare; 401 is never retried by the gateway.
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { createHash, timingSafeEqual } from "node:crypto";
import type { Bridge } from "./bridge.ts";
import { JobError, transport } from "./errors.ts";
import { sleep, type Logger } from "./util.ts";

type Res = { status: number; body: unknown };

export interface ServerOpts { token: string; log: Logger; createHoldMs: number }

export class JobServer {
  readonly b: Bridge;
  readonly o: ServerOpts;
  readonly http: Server;
  /** applied jobs by kind (tests: a retried job is applied once) */
  readonly applied = new Map<string, number>();
  private tok: Buffer;
  constructor(b: Bridge, o: ServerOpts) {
    if (o.token.length < 16) throw new Error("ARENA_BRIDGE_TOKEN must be at least 16 characters");
    this.b = b; this.o = o; this.tok = Buffer.from(o.token);
    this.http = createServer((rq, rs) => { this.handle(rq, rs).catch((e) => { o.log("http_error", { err: String(e?.message ?? e).slice(0, 300) }); send(rs, { status: 500, body: { error: { name: "Internal" } } }); }); });
    this.http.keepAliveTimeout = 65_000;
    this.http.requestTimeout = 120_000;
  }
  listen(port: number, host = "127.0.0.1"): Promise<number> {
    return new Promise((r) => this.http.listen(port, host, () => r((this.http.address() as any).port)));
  }
  close(): Promise<void> { return new Promise((r) => { this.http.closeAllConnections?.(); this.http.close(() => r()); }); }

  private authed(rq: IncomingMessage) {
    const h = String(rq.headers.authorization ?? "");
    if (!h.startsWith("Bearer ")) return false;
    const t = Buffer.from(h.slice(7));
    return t.length === this.tok.length && timingSafeEqual(t, this.tok);
  }

  /** The job wrapper: stored response → join in flight → run, store 200, never store a refusal. */
  private job(key: string | null, m: string | undefined, kind: string, body: unknown, f: () => Promise<unknown>, holdMs?: number): Promise<Res> {
    const wal = this.b.d.wal;
    // bridge-api v1.2 §3 rule 2: a stored response belongs to its key **and** request body
    const h = createHash("sha256").update(JSON.stringify(body ?? null)).digest("hex").slice(0, 32);
    const run = async (): Promise<Res> => {
      if (key) wal.begin(key, m, { kind, body });
      try {
        const res = await f();
        if (key) wal.done(key, res, h);
        this.applied.set(kind, (this.applied.get(kind) ?? 0) + 1);
        return { status: 200, body: res };
      } catch (e) {
        if (key) wal.drop(key);
        if (e instanceof JobError) return { status: e.status, body: e.body };
        this.o.log("job_failed", { kind, m, err: String((e as Error)?.message ?? e).slice(0, 300) });
        return { status: 503, body: transport(String((e as Error)?.message ?? e).slice(0, 200)).body };
      }
    };
    if (key) {
      const stored = wal.response(key, h);
      if (stored !== undefined) return Promise.resolve({ status: 200, body: stored });
    }
    const p = key ? this.b.inflight.run(`${key}#${h}`, run) : run();
    if (!holdMs) return p;
    return Promise.race([p, sleep(holdMs).then((): Res => ({ status: 503, body: { error: { name: "Transport", message: "create in progress: retry with the same Idempotency-Key" } } }))]);
  }

  private async handle(rq: IncomingMessage, rs: ServerResponse) {
    const url = new URL(rq.url ?? "/", "http://x");
    if (url.pathname === "/healthz") return send(rs, { status: 200, body: { ok: true } });
    if (!this.authed(rq)) return send(rs, { status: 401, body: { error: { name: "Unauthorized" } } });
    const key = typeof rq.headers["idempotency-key"] === "string" ? (rq.headers["idempotency-key"] as string) : null;
    const parts = url.pathname.split("/").filter(Boolean); // v1 matches {m} {op}
    if (parts[0] !== "v1" || parts[1] !== "matches") return send(rs, { status: 404, body: { error: { name: "NotFound" } } });
    const b = this.b;
    if (rq.method === "POST") {
      let body: any;
      try { body = await readJson(rq); } catch { return send(rs, { status: 400, body: { error: { name: "BadRequest", message: "JSON body" } } }); }
      if (parts.length === 2) {
        if (!key) return send(rs, { status: 400, body: { error: { name: "BadRequest", message: "Idempotency-Key required" } } });
        return send(rs, await this.job(key, undefined, "create", body, () => b.create(key, body), this.o.createHoldMs));
      }
      const [m, op] = [parts[2], parts[3]];
      if (!key) return send(rs, { status: 400, body: { error: { name: "BadRequest", message: "Idempotency-Key required" } } });
      if (!b.matches.has(m)) return send(rs, { status: 404, body: { error: { name: "UnknownMatch" } } });
      if (op === "commit") return send(rs, await this.job(key, m, "commit", body, () => b.commit(m, key, body)));
      if (op === "reveal") return send(rs, await this.job(key, m, "reveal", body, () => b.reveal(m, key, body)));
      if (op === "advance") return send(rs, await this.job(key, m, "advance", body, () => b.advance(m, key, body)));
      if (op === "abort") return send(rs, await this.job(key, m, "abort", body, () => b.abortJob(m, body)));
      return send(rs, { status: 404, body: { error: { name: "NotFound" } } });
    }
    if (rq.method === "GET" && parts.length === 4) {
      const [m, op] = [parts[2], parts[3]];
      if (!b.matches.has(m)) return send(rs, { status: 404, body: { error: { name: "UnknownMatch" } } });
      const beat = Number(url.searchParams.get("beat") ?? NaN), waitMs = Number(url.searchParams.get("wait_ms") ?? 0);
      if (op === "world") return send(rs, await this.job(null, m, "world", null, () => b.world(m)));
      if (!Number.isInteger(beat)) return send(rs, { status: 400, body: { error: { name: "BadRequest", message: "beat" } } });
      if (op === "deadline") return send(rs, await this.job(null, m, "deadline", null, () => b.deadline(m, beat, waitMs)));
      if (op === "gate") return send(rs, await this.job(null, m, "gate", null, () => b.gate(m, beat, waitMs)));
    }
    return send(rs, { status: 404, body: { error: { name: "NotFound" } } });
  }
}

function send(rs: ServerResponse, r: Res) {
  if (rs.headersSent) return;
  const s = JSON.stringify(r.body);
  const h: Record<string, string | number> = { "content-type": "application/json", "content-length": Buffer.byteLength(s) };
  if (r.status === 503) h["retry-after"] = 1;
  rs.writeHead(r.status, h);
  rs.end(s);
}

function readJson(rq: IncomingMessage): Promise<any> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = [];
    let n = 0;
    rq.on("data", (c: Buffer) => { n += c.length; if (n > 64 * 1024) { reject(new Error("too large")); rq.destroy(); } else chunks.push(c); });
    rq.on("end", () => { try { const s = Buffer.concat(chunks).toString("utf8"); resolve(s ? JSON.parse(s) : {}); } catch (e) { reject(e); } });
    rq.on("error", reject);
  });
}
