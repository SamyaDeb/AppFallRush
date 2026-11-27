// Small shared helpers: sleep, encodings, a JSON-lines logger that never prints key material.
import bs58 from "bs58";

export const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
export const hex = (b: Uint8Array) => Buffer.from(b).toString("hex");
export const unhex = (s: string) => Buffer.from(s, "hex");
export const b58 = (b: Uint8Array) => bs58.encode(b);
export const unb58 = (s: string) => Buffer.from(bs58.decode(s));

/** 32 bytes from base58, or null. */
export function key32(s: unknown): Buffer | null {
  if (typeof s !== "string") return null;
  try { const b = unb58(s); return b.length === 32 ? b : null; } catch { return null; }
}
export function hexN(s: unknown, n: number): Buffer | null {
  if (typeof s !== "string" || s.length !== 2 * n || !/^[0-9a-fA-F]*$/.test(s)) return null;
  return unhex(s);
}

const SECRET_FIELDS = /secret|master|seed_key|privkey|private|token|keypair/i;

export type Logger = (ev: string, o?: Record<string, unknown>) => void;
/** JSON lines on stderr. Fields whose name looks like key material are replaced (never log key material). */
export function makeLogger(quiet = false): Logger {
  return (ev, o = {}) => {
    if (quiet) return;
    const safe: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(o)) safe[k] = SECRET_FIELDS.test(k) ? "[redacted]" : v;
    process.stderr.write(JSON.stringify({ t: new Date().toISOString(), ev, ...safe }) + "\n");
  };
}

export function deferred<T>() {
  let resolve!: (v: T) => void, reject!: (e: unknown) => void;
  const promise = new Promise<T>((a, b) => { resolve = a; reject = b; });
  return { promise, resolve, reject };
}
