// Durable write-ahead job log (bridge-api §3 rule 2: the response of every applied job is stored under its
// Idempotency-Key and returned for any later request with that key; keys live as long as the match).
// One append-only JSON-lines file, each record fsync'd before the caller goes on:
//   {op:"begin", k, m?, job}      a job started (its in-flight state survives a crash)
//   {op:"sig",   k, sig, what}    a signed transaction's signature, written BEFORE it is sent (recovery: getSignatureStatuses)
//   {op:"done",  k, res}          the 200 response
//   {op:"drop",  k}               the job ended without a stored response (a refusal: rule 3, never stored)
//   {op:"match", m, ...}          match registry (arena, match id, masks, state), merged
//   {op:"ev", id, m, ev} / {op:"evack", id}   the event outbox to the gateway
// A torn last line (crash mid-write) is ignored and terminated. One process owns the log: a lock directory next to it
// (pid inside; a stale lock of a dead pid is taken over). Compaction rewrites the file without the keys of finished matches.
import { closeSync, existsSync, fsyncSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, writeSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

export interface JobState { k: string; m?: string; job?: unknown; sigs: { sig: string; what: string }[]; res?: unknown; h?: string; dropped?: boolean }
export interface MatchRec { m: string; [k: string]: unknown }
export interface EventRec { id: number; m: string; ev: Record<string, unknown> }

export class Wal {
  readonly path: string;
  private fd = -1;
  private lockPath: string;
  readonly jobs = new Map<string, JobState>();
  readonly matches = new Map<string, MatchRec>();
  readonly outbox = new Map<number, EventRec>();
  private nextEv = 1;
  /** fsync every record (tests may turn it off for speed; production never) */
  sync: boolean;
  torn = 0;

  constructor(dir: string, o: { sync?: boolean; lock?: boolean } = {}) {
    mkdirSync(dir, { recursive: true, mode: 0o700 });
    this.path = join(dir, "jobs.wal.jsonl");
    this.lockPath = join(dir, "bridge.lock");
    this.sync = o.sync ?? true;
    if (o.lock !== false) this.lock();
    const endsClean = this.replay();
    this.fd = openSync(this.path, "a", 0o600);
    // review M3: a torn last line is terminated, so the next record starts on its own line
    if (!endsClean) { writeSync(this.fd, "\n"); if (this.sync) fsyncSync(this.fd); }
  }

  /** One process per log: an atomic `mkdir` of `bridge.lock/` holding `pid`; a lock whose pid is dead is taken
   * over (after verifying, so two starters cannot both take it). Node has no flock(2); mkdir is atomic on every FS. */
  private lock() {
    for (let i = 0; i < 3; i++) {
      try {
        mkdirSync(this.lockPath);
        writeFileSync(join(this.lockPath, "pid"), String(process.pid), { mode: 0o600 });
        return;
      } catch (e: any) {
        if (e?.code !== "EEXIST") throw e;
        let pid = 0;
        try { pid = Number(readFileSync(join(this.lockPath, "pid"), "utf8")); } catch { /* being written: retry */ }
        let alive = false;
        try { if (pid > 0) { process.kill(pid, 0); alive = true; } } catch (k: any) { alive = k?.code === "EPERM"; }
        if (alive && pid !== process.pid) throw new Error(`the job log ${this.path} is held by pid ${pid} (one bridge process per log)`);
        if (!pid && i === 0) { const t = Date.now(); while (Date.now() - t < 50); continue; }
        rmSync(this.lockPath, { recursive: true, force: true }); // stale: a dead pid (or ours, after an in-process restart)
      }
    }
    throw new Error("could not take the job-log lock");
  }

  /** Returns false when the file does not end with a newline (a torn tail). */
  private replay(): boolean {
    if (!existsSync(this.path)) return true;
    const text = readFileSync(this.path, "utf8");
    const lines = text.split("\n");
    for (const line of lines) {
      if (!line) continue;
      let r: any;
      try { r = JSON.parse(line); } catch { this.torn++; continue; }
      this.apply(r);
    }
    return text.length === 0 || text.endsWith("\n");
  }

  private apply(r: any) {
    switch (r.op) {
      case "begin": { const j = this.jobs.get(r.k) ?? ({ k: r.k, sigs: [] } as JobState); j.m = r.m; j.job = r.job; j.dropped = false; this.jobs.set(r.k, j); break; }
      case "sig": { const j = this.jobs.get(r.k) ?? ({ k: r.k, sigs: [] } as JobState); j.sigs.push({ sig: r.sig, what: r.what }); this.jobs.set(r.k, j); break; }
      case "done": { const j = this.jobs.get(r.k) ?? ({ k: r.k, sigs: [] } as JobState); j.res = r.res; j.h = r.h; this.jobs.set(r.k, j); break; }
      case "drop": { const j = this.jobs.get(r.k); if (j && j.res === undefined) j.dropped = true; break; }
      case "match": { this.matches.set(r.m, { ...(this.matches.get(r.m) ?? {}), ...r, op: undefined } as MatchRec); break; }
      case "ev": { this.outbox.set(r.id, { id: r.id, m: r.m, ev: r.ev }); this.nextEv = Math.max(this.nextEv, r.id + 1); break; }
      case "evack": { this.outbox.delete(r.id); this.nextEv = Math.max(this.nextEv, r.id + 1); break; }
    }
  }

  private write(r: Record<string, unknown>) {
    if (this.fd < 0) throw new Error("the job log is closed");
    this.apply(r);
    writeSync(this.fd, JSON.stringify(r) + "\n");
    if (this.sync) fsyncSync(this.fd);
  }

  /** The stored 200 response of a key, if any; with `h`, only when it was stored for the same request body. */
  response(k: string, h?: string): unknown | undefined {
    const j = this.jobs.get(k);
    if (!j || j.res === undefined) return undefined;
    return h === undefined || j.h === undefined || j.h === h ? j.res : undefined;
  }
  /** Jobs that began but neither finished nor were dropped (a crash in flight). */
  pending(): JobState[] { return [...this.jobs.values()].filter((j) => j.res === undefined && !j.dropped && j.job !== undefined); }

  begin(k: string, m: string | undefined, job: unknown) { this.write({ op: "begin", k, m, job }); }
  sig(k: string, sig: string, what: string) { this.write({ op: "sig", k, sig, what }); }
  done(k: string, res: unknown, h?: string) { this.write({ op: "done", k, res, h }); }
  drop(k: string) { this.write({ op: "drop", k }); }
  match(m: string, fields: Record<string, unknown>) { this.write({ op: "match", m, ...fields }); }
  event(m: string, ev: Record<string, unknown>): number { const id = this.nextEv++; this.write({ op: "ev", id, m, ev }); return id; }
  ack(id: number) { this.write({ op: "evack", id }); }

  /** Rewrites the log without the job keys of matches in `finished` (their keys outlived the match). */
  compact(finished: Set<string>) {
    const tmp = this.path + ".tmp";
    const out: string[] = [];
    for (const m of this.matches.values()) if (!finished.has(m.m)) out.push(JSON.stringify({ ...m, op: "match" }));
    for (const j of this.jobs.values()) {
      if (j.m && finished.has(j.m)) continue;
      if (j.job !== undefined || j.res !== undefined) out.push(JSON.stringify({ op: "begin", k: j.k, m: j.m, job: j.job }));
      for (const s of j.sigs) out.push(JSON.stringify({ op: "sig", k: j.k, sig: s.sig, what: s.what }));
      if (j.res !== undefined) out.push(JSON.stringify({ op: "done", k: j.k, res: j.res, h: j.h }));
      else if (j.dropped) out.push(JSON.stringify({ op: "drop", k: j.k }));
    }
    for (const e of this.outbox.values()) out.push(JSON.stringify({ op: "ev", id: e.id, m: e.m, ev: e.ev }));
    writeFileSync(tmp, out.join("\n") + (out.length ? "\n" : ""), { mode: 0o600 });
    const fd = openSync(tmp, "r"); fsyncSync(fd); closeSync(fd);
    closeSync(this.fd);
    renameSync(tmp, this.path);
    const dfd = openSync(dirname(this.path), "r"); try { fsyncSync(dfd); } catch {} closeSync(dfd);
    for (const k of [...this.jobs.keys()]) { const j = this.jobs.get(k)!; if (j.m && finished.has(j.m)) this.jobs.delete(k); }
    for (const m of finished) this.matches.delete(m);
    this.fd = openSync(this.path, "a", 0o600);
  }

  close() {
    if (this.fd >= 0) { closeSync(this.fd); this.fd = -1; }
    try { if (readFileSync(join(this.lockPath, "pid"), "utf8") === String(process.pid)) rmSync(this.lockPath, { recursive: true, force: true }); } catch {}
  }
}

/** In-flight de-duplication: a second request with a key that is running joins the first. */
export class InFlight {
  private running = new Map<string, Promise<unknown>>();
  run<T>(k: string, f: () => Promise<T>): Promise<T> {
    const p = this.running.get(k);
    if (p) return p as Promise<T>;
    const q = f().finally(() => this.running.delete(k));
    this.running.set(k, q);
    return q;
  }
  has(k: string) { return this.running.has(k); }
  get size() { return this.running.size; }
}
