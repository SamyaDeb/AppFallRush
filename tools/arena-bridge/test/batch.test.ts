// Batching: coalescing (max / linger), the pre-batch re-read that answers satisfied jobs locally, a failed batch's
// instruction index mapped back to its job, every other instruction resent alone in parallel.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey, TransactionInstruction } from "@solana/web3.js";
import { Coalescer, type BatchItem } from "../src/batch.ts";
import { programError, transport } from "../src/errors.ts";

const P = new PublicKey(Buffer.alloc(32, 9));
const ixOf = (slot: number) => new TransactionInstruction({ programId: P, keys: [], data: Buffer.from([slot]) });

/** A lane whose transactions fail when they contain a "bad" slot (with that instruction's index) */
function fakeLane(bad: Set<number>, log: number[][], transportFail = false) {
  return {
    payer: { publicKey: P },
    exec: async (ixs: TransactionInstruction[], _s: Keypair[], onSigned: (s: string) => void) => {
      const slots = ixs.map((i) => i.data[0]);
      log.push(slots);
      const sig = `sig-${slots.join("-")}`;
      onSigned(sig);
      await new Promise((r) => setTimeout(r, 2));
      if (transportFail && slots.length > 1) return { ok: false, sig: "", err: { Transport: "x" }, preflight: false };
      const i = slots.findIndex((s) => bad.has(s));
      return i < 0 ? { ok: true, sig } : { ok: false, sig, err: { InstructionError: [i, { Custom: 6103 }] }, preflight: true };
    },
  } as any;
}

function hooks(done: Set<number>, signed: Map<string, string>) {
  return {
    settle: async (items: BatchItem<{ tx: string }>[]) => items.map((it) => (done.has(it.slot) ? { result: { tx: "earlier" } } : { send: true as const })),
    onSigned: (items: BatchItem<{ tx: string }>[], sig: string) => items.forEach((it) => signed.set(it.key, sig)),
    ok: (_: BatchItem<{ tx: string }>, sig: string) => ({ tx: sig }),
    onFailure: async (_it: BatchItem<{ tx: string }>, f: any) => (f.custom !== null ? { error: programError(f.custom) } : { error: transport("x") }),
  };
}

test("12 concurrent commits → batches of 5, 5, 2; a job already landed is answered from the chain read", async () => {
  const log: number[][] = [], signed = new Map<string, string>();
  const q = new Coalescer<{ tx: string }>(() => fakeLane(new Set(), log), hooks(new Set([7]), signed), 5, 30);
  const out = await Promise.all(Array.from({ length: 12 }, (_, s) => q.add(`commit:m:0:${s}`, s, () => ixOf(s), [])));
  assert.deepEqual(log.map((b) => b.length), [5, 4, 2], "slot 7 (second batch) was satisfied before building");
  assert.equal(out[7].tx, "earlier");
  assert.equal(out[0].tx, out[4].tx, "one transaction for the first five");
  assert.equal(q.stats.settledLocally, 1);
  assert.equal(signed.get("commit:m:0:0"), out[0].tx, "the signature was written ahead for every job in the batch");
});

test("linger: a lone job flushes after lingerMs", async () => {
  const log: number[][] = [];
  const q = new Coalescer<{ tx: string }>(() => fakeLane(new Set(), log), hooks(new Set(), new Map()), 12, 25);
  const t0 = Date.now();
  await q.add("reveal:m:0:3", 3, () => ixOf(3), []);
  assert.ok(Date.now() - t0 >= 20);
  assert.deepEqual(log, [[3]]);
});

test("a failed batch: the failing index maps to its job (SlotOut), the others are resent alone, in parallel", async () => {
  const log: number[][] = [];
  const q = new Coalescer<{ tx: string }>(() => fakeLane(new Set([2]), log), hooks(new Set(), new Map()), 5, 5);
  const res = await Promise.allSettled([0, 1, 2, 3, 4].map((s) => q.add(`commit:m:0:${s}`, s, () => ixOf(s), [])));
  assert.equal(res[2].status, "rejected");
  assert.equal(((res[2] as PromiseRejectedResult).reason as any).body.error.name, "SlotOut");
  for (const i of [0, 1, 3, 4]) assert.equal(res[i].status, "fulfilled", `job ${i}`);
  assert.deepEqual(log[0], [0, 1, 2, 3, 4]);
  assert.deepEqual(log.slice(1).map((b) => b.length), [1, 1, 1, 1], "singles");
  assert.ok(!log.slice(1).some((b) => b[0] === 2), "the blamed job is not resent");
  assert.equal(q.stats.singles, 4);
});

test("a batch failure without an index (transport): every job resent alone and answered on its own", async () => {
  const log: number[][] = [];
  const q = new Coalescer<{ tx: string }>(() => fakeLane(new Set([4]), log, true), hooks(new Set(), new Map()), 5, 5);
  const res = await Promise.allSettled([0, 1, 2, 3, 4].map((s) => q.add(`k${s}`, s, () => ixOf(s), [])));
  assert.deepEqual(res.map((r) => r.status), ["fulfilled", "fulfilled", "fulfilled", "fulfilled", "rejected"]);
  assert.equal(log.length, 1 + 5);
});

test("M4: the instruction is built with the payer of the lane that sends it (failover between add and flush)", async () => {
  const lanes = [{ payer: { publicKey: new PublicKey(Buffer.alloc(32, 1)) } }, { payer: { publicKey: new PublicKey(Buffer.alloc(32, 2)) } }].map((l) => ({
    ...l, exec: async (ixs: TransactionInstruction[]) => (ixs[0].keys[0].pubkey.equals(l.payer.publicKey) ? { ok: true, sig: "s" } : { ok: false, sig: "s", err: "MissingSignature", preflight: true }),
  }));
  let cur = 0;
  const q = new Coalescer<{ tx: string }>(() => lanes[cur] as any, hooks(new Set(), new Map()), 12, 20);
  const p = q.add("reveal:m:0:0", 0, (payer) => new TransactionInstruction({ programId: P, keys: [{ pubkey: payer, isSigner: true, isWritable: false }], data: Buffer.from([0]) }), []);
  cur = 1; // the decision lane went down after the job was queued
  assert.deepEqual(await p, { tx: "s" });
});
