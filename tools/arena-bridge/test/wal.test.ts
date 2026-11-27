// The write-ahead job log: replay after a crash (torn last line), stored responses, pending jobs, signatures written
// before sending, the one-process lock, compaction; in-flight de-duplication.
import { test } from "node:test";
import assert from "node:assert/strict";
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { InFlight, Wal } from "../src/wal.ts";
import { tmp } from "./helpers.ts";

test("WAL replay after a crash: stored responses, pending jobs with their signatures, refusals not stored, torn tail", () => {
  const dir = tmp();
  const w = new Wal(dir);
  w.match("M1", { arenaId: 5, state: "running" });
  w.begin("commit:M1:0:0", "M1", { beat: 0 }); w.sig("commit:M1:0:0", "SIG_A", "commit"); w.done("commit:M1:0:0", { tx: "SIG_A" });
  w.begin("commit:M1:0:1", "M1", { beat: 0 }); w.sig("commit:M1:0:1", "SIG_B", "commit"); // crash after sending, before done
  w.begin("reveal:M1:0:0", "M1", { beat: 0 }); w.drop("reveal:M1:0:0"); // RevealNotOpen: not stored
  const ev = w.event("M1", { kind: "GateReached", beat: 0 });
  w.event("M1", { kind: "GateReached", beat: 1 }); w.ack(ev);
  // simulate the crash: no close, plus a torn half record at the end
  appendFileSync(join(dir, "jobs.wal.jsonl"), '{"op":"done","k":"commit:M1:0:1","res":{"tx"');
  mkdirSync(join(dir, "bridge.lock"), { recursive: true }); writeFileSync(join(dir, "bridge.lock", "pid"), "999999"); // the dead process's lock
  const r = new Wal(dir);
  assert.equal(r.torn, 1);
  assert.deepEqual(r.response("commit:M1:0:0"), { tx: "SIG_A" });
  assert.equal(r.response("commit:M1:0:1"), undefined, "the torn done never counted");
  assert.deepEqual(r.pending().map((j) => [j.k, j.sigs.map((s) => s.sig)]), [["commit:M1:0:1", ["SIG_B"]]], "in flight at the crash, with the signature to recover");
  assert.equal(r.response("reveal:M1:0:0"), undefined, "a refusal is never stored");
  assert.deepEqual([...r.outbox.values()].map((e) => e.ev.beat), [1], "the unacknowledged event is re-pushed");
  assert.equal(r.matches.get("M1")!.arenaId, 5);
  r.close();
  w.close();
});

test("WAL lock: a second live process is refused; compaction drops finished matches only", () => {
  const dir = tmp();
  const w = new Wal(dir);
  writeFileSync(join(dir, "bridge.lock", "pid"), String(process.ppid)); // a live pid that is not ours
  assert.throws(() => new Wal(dir), /held by pid/);
  writeFileSync(join(dir, "bridge.lock", "pid"), String(process.pid));
  w.match("A", { state: "settled" }); w.match("B", { state: "running" });
  w.begin("k:A", "A", {}); w.done("k:A", { tx: "a" });
  w.begin("k:B", "B", {}); w.sig("k:B", "s", "x"); w.done("k:B", { tx: "b" });
  w.compact(new Set(["A"]));
  w.begin("k:B2", "B", {});
  w.close();
  const r = new Wal(dir);
  assert.equal(r.response("k:A"), undefined);
  assert.deepEqual(r.response("k:B"), { tx: "b" });
  assert.equal(r.jobs.get("k:B")!.sigs[0].sig, "s");
  assert.ok(r.jobs.has("k:B2"));
  assert.ok(!r.matches.has("A") && r.matches.has("B"));
  assert.ok(!readFileSync(join(dir, "jobs.wal.jsonl"), "utf8").includes('"k:A"'));
  r.close();
});

test("in-flight de-duplication: concurrent requests with one key run the job once", async () => {
  const f = new InFlight();
  let runs = 0;
  const job = () => f.run("create:x", async () => { runs++; await new Promise((r) => setTimeout(r, 30)); return runs; });
  const out = await Promise.all([job(), job(), job()]);
  assert.deepEqual(out, [1, 1, 1]);
  assert.equal(runs, 1);
  assert.equal(await job(), 2, "after it finished, a new run (the stored response is the WAL's job)");
});
