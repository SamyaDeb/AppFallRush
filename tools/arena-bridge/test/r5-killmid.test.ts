// The killmid gate run at d0370c7 (docs/proof/a4/r5/20261128T042750Z-gate-killmid-d0370c7): "no partial commit mask"
// at every try, so no kill. Cause: the gateway sends a beat's commits all at once (beat.rs decide: join_all over every
// eligible seat) and the bridge lands them together, so the chain's commit mask goes 0 → full; holding back some
// seats' acts at the gateway only delays that burst. Fix: the commit-hold proxy (r5/proxy.ts) parks the held group's
// commit jobs between gateway and bridge until the bridge was killed and restarted.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair } from "@solana/web3.js";
import { randomBytes } from "node:crypto";
import { startEmulated } from "../src/app.ts";
import { Emulator } from "../src/emulator/chain.ts";
import { decodeArena } from "../src/layout.ts";
import { CommitHoldProxy, isHeldCommit } from "../r5/proxy.ts";
import { partialCommit, waitPartial } from "../r5/kill.ts";
import { Client, TOKEN, commitOf, tmp } from "./helpers.ts";

const fast = { ticksPerCrank: 60, vrfMs: 50, slotMs: 50 };

async function stack() {
  const dir = tmp(), authority = Keypair.generate(), master = randomBytes(32);
  const emu = new Emulator({ authority: authority.publicKey, version: "1.2", ...fast });
  emu.setupArena(5);
  const st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, authority, master, arenaIds: [5], version: "1.2", walSync: false });
  const c = new Client(st.url);
  const cr = await c.create({ agent_mask: 0b111 });
  assert.equal(cr.status, 200, JSON.stringify(cr.body));
  const { arena, match: m } = cr.body;
  const chain = () => { const a = decodeArena(emu.get(emu.pdas.arena(5))!.data); return { commitMask: a.commitMask, beat: a.beat }; };
  return { dir, authority, master, emu, st, arena, m, chain };
}

test("killmid cause: the gateway's all-at-once commits never show a partial mask (0 → full)", async () => {
  const { st, arena, m, chain } = await stack();
  try {
    const c = new Client(st.url), beat = chain().beat, seen = new Set<number>();
    const iv = setInterval(() => seen.add(chain().commitMask), 1);
    // as beat.rs decide: every eligible seat's commit at once
    const r = await Promise.all([0, 1, 2].map((s) => c.commit(m, beat, s, commitOf(arena, m, s, beat))));
    clearInterval(iv); seen.add(chain().commitMask);
    assert.ok(r.every((x) => x.status === 200));
    assert.ok([...seen].every((k) => k === 0 || k === 0b111), `masks seen: ${[...seen]}`);
    assert.equal([...seen].some((k) => partialCommit({ commitMask: k, beat }, beat, [0], [1, 2])), false, "no kill possible");
  } finally { await st.stop(); }
});

test("killmid fix: the proxy parks the held seats' commits; the chain shows the partial mask of that beat; after a kill + restart the parked commits land", async () => {
  const s0 = await stack();
  const { emu, arena, m, chain, dir, authority, master } = s0;
  let st = s0.st;
  const port = Number(new URL(st.url).port);
  const proxy = new CommitHoldProxy({ host: "127.0.0.1", port });
  const pp = await proxy.listen(0);
  try {
    const gw = new Client(`http://127.0.0.1:${pp}`), beat = chain().beat;
    proxy.arm(beat, [1, 2]);
    // the gateway's burst, through the proxy
    const burst = Promise.all([0, 1, 2].map((s) => gw.commit(m, beat, s, commitOf(arena, m, s, beat))));
    assert.equal(await waitPartial(chain, beat, [0], [1, 2], 10_000, 5), true, "a partial mask of this beat");
    assert.equal(chain().commitMask, 0b001, "only the first group landed");
    assert.equal(proxy.heldCount, 2, "both held commits parked");
    // the kill: the bridge dies mid-beat with commits in flight, restarts on the same port, the parked ones go to it
    await st.crash();
    st = await startEmulated({ dataDir: dir, token: TOKEN, emulator: emu, authority, master, arenaIds: [5], version: "1.2", walSync: false, port });
    proxy.release();
    const r = await burst;
    assert.deepEqual(r.map((x) => x.status), [200, 200, 200], JSON.stringify(r.map((x) => x.body)));
    assert.equal(chain().commitMask, 0b111, "all three on chain after the restart");
  } finally { await proxy.close(); await st.stop(); }
});

test("proxy: only commit jobs of held slots of the armed beat are parked", () => {
  const body = (beat: number, slot: number) => Buffer.from(JSON.stringify({ beat, slot, commit: "00" }));
  const hold = { beat: 7, held: new Set([2, 5]) };
  assert.equal(isHeldCommit("POST", "/v1/matches/abc/commit", body(7, 2), hold), true);
  assert.equal(isHeldCommit("POST", "/v1/matches/abc/commit", body(7, 1), hold), false, "a first-group slot");
  assert.equal(isHeldCommit("POST", "/v1/matches/abc/commit", body(8, 2), hold), false, "another beat");
  assert.equal(isHeldCommit("POST", "/v1/matches/abc/reveal", body(7, 2), hold), false, "reveals pass");
  assert.equal(isHeldCommit("POST", "/v1/matches/abc/commit", body(7, 2), null), false, "not armed");
  assert.equal(isHeldCommit("GET", "/v1/matches/abc/commit", body(7, 2), hold), false);
});
