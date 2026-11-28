// R5 harness logic (tools/arena-bridge/r5/kill.ts): the mid-beat kill waits for a partial commit mask (A4 §9.6 item
// 3) and the kill window fits --rounds full.
import { test } from "node:test";
import assert from "node:assert/strict";
import { crownGate, runVerdict } from "../r5/gates.ts";
import { killBeat, killWindow, partialCommit, splitForKill, waitPartial } from "../r5/kill.ts";

const seq = (...xs: number[]) => { let i = 0; return () => xs[i++ % xs.length]; };

test("R5 kill: the window fits the rounds (full reaches past round 1), R5_KILL_FROM / R5_KILL_TO override", () => {
  assert.deepEqual(killWindow("final_only"), [3, 12]);
  const [f, t] = killWindow("full");
  assert.ok(f === 3 && t > 12 && t < 135, `full: ${f}-${t} inside a League's 135+ decision beats`);
  assert.deepEqual(killWindow("full", { R5_KILL_FROM: "40", R5_KILL_TO: "50" }), [40, 50]);
  assert.throws(() => killWindow("full", { R5_KILL_FROM: "9", R5_KILL_TO: "2" }));
  assert.equal(killBeat("full", seq(0.999)), t);
  assert.equal(killBeat("final_only", seq(0)), 3);
});

test("R5 kill mid-beat: split the live seats, and only a partial commit mask of this beat counts", async () => {
  assert.equal(splitForKill([4], seq(0.5)), null, "one live seat: no partial mask possible");
  const sp = splitForKill([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], seq(0.3, 0.7, 0.1, 0.9))!;
  assert.equal(sp.first.length + sp.held.length, 12);
  assert.ok(sp.first.length >= 1 && sp.held.length >= 1);
  assert.equal(new Set([...sp.first, ...sp.held]).size, 12);
  const bit = (xs: number[]) => xs.reduce((m, s) => m | (1 << s), 0);
  assert.equal(partialCommit({ commitMask: 0, beat: 7 }, 7, sp.first, sp.held), false, "mask 0 (the killmid dry run): no kill");
  assert.equal(partialCommit({ commitMask: 0xfff, beat: 7 }, 7, sp.first, sp.held), false, "everyone committed (or the previous beat's mask)");
  assert.equal(partialCommit({ commitMask: 1 << sp.first[0], beat: 7 }, 7, sp.first, sp.held), true, "some of the first group, none held back");
  assert.equal(partialCommit({ commitMask: bit(sp.first) | (1 << sp.held[0]), beat: 7 }, 7, sp.first, sp.held), false, "a held-back seat's bit: not this beat's partial mask");
  assert.equal(partialCommit({ commitMask: 1 << sp.first[0], beat: 7, advanced: true }, 7, sp.first, sp.held), false, "already advanced");
  assert.equal(partialCommit({ commitMask: 1 << sp.first[0], beat: 6 }, 7, sp.first, sp.held), false, "the previous beat's partial mask is not this beat's");
  // waitPartial: polls until the mask turns partial; times out on a mask that never does
  let mask = 0;
  setTimeout(() => { mask = 1 << sp.first[0]; }, 60);
  assert.equal(await waitPartial(() => ({ commitMask: mask, beat: 7 }), 7, sp.first, sp.held, 2_000, 5), true);
  assert.equal(await waitPartial(() => ({ commitMask: 0, beat: 7 }), 7, sp.first, sp.held, 80, 5), false);
});

test("R5 Crown gate: VAULT, not NO_CROWN, Crown owner = receipt vault = the ArenaVault PDA; never passes on missing data", () => {
  const V = "Vau1t", base = { claimPub: "Claim", championKind: "HOUSE", receipt: { flags: 1 | 4, xflags: 1 | 8, vault: V }, vaultPda: V, crownOwner: V };
  assert.deepEqual(crownGate(base), { evaluated: true, ok: true });
  assert.equal(crownGate({ ...base, vaultPda: null, crownOwner: null }).ok, false, "null === null is no pass");
  assert.equal(crownGate({ ...base, crownOwner: null }).ok, false, "no Crown asset");
  assert.equal(crownGate({ ...base, crownOwner: "Someone" }).ok, false);
  assert.equal(crownGate({ ...base, receipt: { ...base.receipt, vault: "OtherVault" } }).ok, false, "the receipt's vault");
  assert.equal(crownGate({ ...base, receipt: { flags: 1 | 16, xflags: 8, vault: null } }).ok, false, "NO_CROWN");
  assert.equal(crownGate({ ...base, receipt: null }).ok, false, "no settle");
  assert.deepEqual(crownGate({ ...base, championKind: "AGENT" }).evaluated, false);
  assert.deepEqual(crownGate({ ...base, claimPub: null }).evaluated, false);
});

test("R5 verdict: one pass/fail over every gate check; a missing settle or no evaluated Crown fails the run", () => {
  const V = "Vau1t";
  const good = (i: number) => ({
    match: i, outcome: "finished", chainStatus: "completed", preview: { replayBeats: 30, compared: 30, equal: 30, missingChain: [], verifyBad: [], reloads: 0 }, p0: { total: 0 },
    settle: { owner: "program (back on Solana)", crownGate: crownGate({ claimPub: "C", championKind: "HOUSE", receipt: { flags: 5, xflags: 9, vault: V }, vaultPda: V, crownOwner: V }) },
    econ: { markets: [0, 1, 2, 3, 4].map((k) => ({ k, match: true, status: 3 })), drop: { kind: 3 } }, kill: { mode: "mid-beat", beat: 9, restartOk: true, partialSeen: true },
  });
  const o = { econ: "bridge", kill: "mid-beat", claimPub: "C" };
  const ok = runVerdict([good(0), good(1)], o);
  assert.equal(ok.pass, true, JSON.stringify(ok.failed));
  assert.deepEqual(ok.crownGate, { evaluated: 2, ok: true });
  const f = (mut: (x: any) => void, want: string) => { const x = good(0); mut(x); const v = runVerdict([x], o); assert.equal(v.pass, false, want); assert.ok(v.failed.some((n) => n.includes(want)), `${want}: ${v.failed}`); };
  f((x) => { x.preview.equal = 29; }, "display_eq_chain");
  f((x) => { x.preview.compared = 0; x.preview.equal = 0; }, "display_eq_chain");
  f((x) => { x.p0.total = 1; }, "p0_zero");
  f((x) => { x.chainStatus = "aborted"; }, "finished");
  f((x) => { x.econ.markets[4].status = 1; }, "markets_settled");
  f((x) => { x.econ.drop = null; }, "drop_landed");
  f((x) => { x.kill.partialSeen = false; }, "kill_resumed");
  f((x) => { x.kill.restartOk = false; }, "kill_resumed");
  f((x) => { x.settle = null; }, "crown_gate");
  f((x) => { x.settle.crownGate = crownGate({ claimPub: "C", championKind: "HOUSE", receipt: { flags: 5, xflags: 9, vault: V }, vaultPda: V, crownOwner: "X" }); }, "crown_gate");
  f((x) => { x.settle.crownGate = { evaluated: false, ok: null }; }, "crown_gate_evaluated");
  assert.equal(runVerdict([], o).pass, false, "no match ran");
  assert.equal(runVerdict([{ match: 0, outcome: "driver_error" }], o).pass, false);
});
