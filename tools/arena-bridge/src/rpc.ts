// JSON-RPC to the base layer and the rollup. Every call has a deadline (web3.js has none: tools/keeper/lib.ts
// RPC_TIMEOUT_MS, harden note); 429 / 5xx / timeouts / connect errors are `RpcError(transient)` and are retried with
// backoff by `withRetry`, never mistaken for a program result. The emulator (src/emulator) implements `RpcTransport`
// in-process, so every unit test drives the same client code.
import { sleep } from "./util.ts";

export class RpcError extends Error {
  transient: boolean;
  code?: number;
  data?: unknown;
  constructor(msg: string, transient: boolean, code?: number, data?: unknown) { super(msg); this.transient = transient; this.code = code; this.data = data; }
}

/** One JSON-RPC request → its `result` (throws RpcError). */
export type RpcTransport = (method: string, params: unknown[]) => Promise<any>;

export function httpTransport(url: string, timeoutMs = 15_000): RpcTransport {
  let id = 0;
  return async (method, params) => {
    let r: Response;
    try {
      r = await fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id: ++id, method, params }), signal: AbortSignal.timeout(timeoutMs) });
    } catch (e) {
      throw new RpcError(`${method}: ${(e as Error)?.name === "TimeoutError" ? "timeout" : "connect error"}`, true);
    }
    if (r.status === 429 || r.status >= 500) throw new RpcError(`${method}: HTTP ${r.status}`, true, r.status);
    let v: any;
    try { v = await r.json(); } catch { throw new RpcError(`${method}: bad JSON (HTTP ${r.status})`, true); }
    if (v.error) {
      // -32005 node behind / -32004 block not available / 429-like messages are transient
      const transient = [-32005, -32004, -32007, -32014].includes(v.error.code) || /too many|rate|timeout/i.test(String(v.error.message));
      throw new RpcError(`${method}: ${v.error.message}`, transient, v.error.code, v.error.data);
    }
    return v.result;
  };
}

export interface AccountInfo { data: Buffer; owner: string; lamports: number }
export interface SigStatus { slot: number; err: any; confirmationStatus?: string }

/** The calls the bridge makes, typed. */
export class Rpc {
  readonly t: RpcTransport;
  readonly name: string;
  /** requests by method (tests / metrics: polling, one in flight) */
  readonly counts = new Map<string, number>();
  /** the highest context slot any response carried (feeds the lanes' slot clocks) */
  slotSeen = 0;
  private see(slot: number | undefined) { if (slot && slot > this.slotSeen) this.slotSeen = slot; }
  constructor(t: RpcTransport, name = "rpc") { this.t = t; this.name = name; }
  private call(method: string, params: unknown[]) {
    this.counts.set(method, (this.counts.get(method) ?? 0) + 1);
    return this.t(method, params);
  }
  async getMultipleAccounts(keys: string[], commitment = "processed"): Promise<{ slot: number; value: (AccountInfo | null)[] }> {
    const r = await this.call("getMultipleAccounts", [keys, { encoding: "base64", commitment }]);
    this.see(r.context?.slot);
    return { slot: r.context.slot, value: r.value.map((a: any) => (a ? { data: Buffer.from(a.data[0], "base64"), owner: a.owner, lamports: a.lamports } : null)) };
  }
  async getSlot(commitment = "processed"): Promise<number> { const s = await this.call("getSlot", [{ commitment }]); this.see(s); return s; }
  async getLatestBlockhash(commitment = "processed"): Promise<{ slot: number; blockhash: string; lastValidBlockHeight: number }> {
    const r = await this.call("getLatestBlockhash", [{ commitment }]);
    this.see(r.context?.slot);
    return { slot: r.context.slot, ...r.value };
  }
  async getGenesisHash(): Promise<string> { return this.call("getGenesisHash", []); }
  /** Returns the signature. With preflight, a program error comes back as RpcError with `data.err` (InstructionError). */
  async sendTransaction(raw: Buffer, skipPreflight: boolean): Promise<string> {
    return this.call("sendTransaction", [raw.toString("base64"), { encoding: "base64", skipPreflight, preflightCommitment: "processed", maxRetries: 0 }]);
  }
  async getSignatureStatuses(sigs: string[]): Promise<(SigStatus | null)[]> {
    const r = await this.call("getSignatureStatuses", [sigs, { searchTransactionHistory: false }]);
    this.see(r.context?.slot);
    return r.value;
  }
  async getTransaction(sig: string): Promise<{ err: any; cu: number | null; logs: string[] } | null> {
    const r = await this.call("getTransaction", [sig, { encoding: "json", commitment: "confirmed", maxSupportedTransactionVersion: 0 }]);
    return r ? { err: r.meta?.err ?? null, cu: r.meta?.computeUnitsConsumed ?? null, logs: r.meta?.logMessages ?? [] } : null;
  }
}

/** Retries transient RPC failures (timeouts, 429, 5xx, connect) with capped exponential backoff + jitter. */
export async function withRetry<T>(f: () => Promise<T>, o: { tries?: number; baseMs?: number; maxMs?: number; onRetry?: (e: RpcError, i: number) => void } = {}): Promise<T> {
  const tries = o.tries ?? 8, base = o.baseMs ?? 100, max = o.maxMs ?? 4_000;
  for (let i = 0; ; i++) {
    try { return await f(); }
    catch (e) {
      if (!(e instanceof RpcError) || !e.transient || i >= tries - 1) throw e;
      o.onRetry?.(e, i);
      const d = Math.min(max, base * 2 ** i);
      await sleep(Math.round(d * (0.75 + Math.random() * 0.5)));
    }
  }
}
