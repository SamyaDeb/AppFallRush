// Test helpers: a bridge-api client (the gateway's HttpBridge in miniature) and the gateway's commitment / salt rules.
import { createHmac, randomBytes } from "node:crypto";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { commitment } from "../src/ix.ts";
import { unb58 } from "../src/util.ts";

export const TOKEN = "bridge-contract-token-0123456789";
export const tmp = () => mkdtempSync(join(tmpdir(), "arena-bridge-test-"));

export class Client {
  url: string; token: string;
  constructor(url: string, token = TOKEN) { this.url = url; this.token = token; }
  async req(method: string, path: string, body?: unknown, key?: string): Promise<{ status: number; body: any }> {
    const h: Record<string, string> = { authorization: `Bearer ${this.token}`, "content-type": "application/json" };
    if (key) h["idempotency-key"] = key;
    const r = await fetch(this.url + path, { method, headers: h, body: body === undefined ? undefined : JSON.stringify(body) });
    return { status: r.status, body: await r.json().catch(() => null) };
  }
  /** retries 503 like the gateway (same key) */
  async job(method: string, path: string, body: unknown, key?: string, tries = 20) {
    for (let i = 0; ; i++) {
      const r = await this.req(method, path, body, key);
      if (r.status !== 503 || i >= tries) return r;
      await new Promise((x) => setTimeout(x, 50));
    }
  }
  create(body: unknown, nonce = randomBytes(12).toString("hex")) { return this.job("POST", "/v1/matches", body, `create:${nonce}`); }
  commit(m: string, beat: number, slot: number, c: Buffer) { return this.job("POST", `/v1/matches/${m}/commit`, { beat, slot, commit: c.toString("hex") }, `commit:${m}:${beat}:${slot}`); }
  reveal(m: string, beat: number, slot: number, code: number, arg: number, salt: Buffer) { return this.job("POST", `/v1/matches/${m}/reveal`, { beat, slot, code, arg, salt: salt.toString("hex") }, `reveal:${m}:${beat}:${slot}`); }
  advance(m: string, beat: number) { return this.job("POST", `/v1/matches/${m}/advance`, { beat }, `advance:${m}:${beat}`); }
  world(m: string) { return this.job("GET", `/v1/matches/${m}/world`, undefined); }
  async awaitGate(m: string, beat: number, ms = 20_000) {
    const t0 = Date.now();
    for (;;) {
      const w = await this.world(m);
      if (w.status === 200 && w.body.beat > beat && w.body.gate_reached) return w.body;
      if (Date.now() - t0 > ms) throw new Error(`gate of beat ${beat} not reached: ${JSON.stringify(w.body).slice(0, 200)}`);
      await new Promise((x) => setTimeout(x, 150));
    }
  }
}

/** The gateway's HMAC salts (deterministic per match/slot/beat). */
export const salt = (m: string, slot: number, beat: number) => createHmac("sha256", "test-salt").update(`${m}:${slot}:${beat}`).digest().subarray(0, 16);
export const AUTO: [number, number] = [0, -1];
export function commitOf(arena: string, m: string, slot: number, beat: number, code = 0, arg = -1) {
  return commitment(unb58(arena), unb58(m), slot, beat, code, arg, salt(m, slot, beat));
}

/** One beat the gateway's way: commit × elig (concurrently, v1.2 style) → reveal × committed → advance → gate. */
export async function playBeat(c: Client, arena: string, m: string, beat: number, elig: number, opts: { serial?: boolean } = {}) {
  const slots = [...Array(12).keys()].filter((s) => (elig >> s) & 1);
  const run = async <T,>(f: (s: number) => Promise<T>) => (opts.serial ? slots.reduce(async (p, s) => { await p; await f(s); }, Promise.resolve()) : Promise.all(slots.map(f)));
  await run(async (s) => { const r = await c.commit(m, beat, s, commitOf(arena, m, s, beat)); if (r.status !== 200) throw new Error(`commit ${beat}/${s}: ${r.status} ${JSON.stringify(r.body)}`); });
  await run(async (s) => { const r = await c.reveal(m, beat, s, 0, -1, salt(m, s, beat)); if (r.status !== 200) throw new Error(`reveal ${beat}/${s}: ${r.status} ${JSON.stringify(r.body)}`); });
  const a = await c.advance(m, beat);
  if (a.status !== 200) throw new Error(`advance ${beat}: ${a.status} ${JSON.stringify(a.body)}`);
  return c.awaitGate(m, beat);
}
