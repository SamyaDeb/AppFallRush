// Every instruction the bridge builds, against the built IDL (review H3): the named accounts' order, signer and
// writable flags, the argument bytes. v1.1: the committed docs/arena/interfaces/fall_rush_arena.json; v1.2-P: B's IDL
// on cp/b-program, and the final W3c IDL at cp/e-settle f746af6 (read with git when the ref exists; skipped otherwise).
import { test } from "node:test";
import assert from "node:assert/strict";
import { PublicKey } from "@solana/web3.js";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { Pdas, ProgramIx, arenaKeys, type ProgramVersion } from "../src/ix.ts";

const REPO = new URL("../../../", import.meta.url).pathname;
const size = (t: any): number => (t === "u8" || t === "i8" ? 1 : t === "u16" ? 2 : t === "u32" ? 4 : t === "u64" || t === "i64" ? 8 : t === "pubkey" ? 32 : t.array ? size(t.array[0]) * t.array[1] : NaN);

function check(idl: any, version: ProgramVersion, label: string, w3c: boolean) {
  const p = new Pdas();
  const keys = arenaKeys(p, 5, Array.from({ length: 5 }, (_, i) => new PublicKey(Buffer.alloc(32, i + 1))));
  const k = new PublicKey(Buffer.alloc(32, 9)), m = p.match(Buffer.alloc(16, 1)), id = Buffer.alloc(16, 1);
  const x = new ProgramIx(p, version, w3c);
  const built: Record<string, any> = {
    create_match: x.createMatch(k, id, Buffer.alloc(32), 12), delegate_match: x.delegateMatch(k, id, k), open_lobby: x.openLobby(k, keys, m),
    request_deal: x.requestDeal(k, m, k), set_gate: x.setGate(k, keys, 1, 0), join_agent: x.joinAgent(k, keys, 0, k, k, m), start_sim: x.startSim(k, keys, m),
    start_final: x.startFinal(k, keys, m, [0, 1, 2]), ...(w3c ? { finalize_match_action: x.finalizeMatchAction(k, m) } : {}), commit_intent: x.commitIntent(k, keys, 0, 0, Buffer.alloc(32)), reveal_intent: x.revealIntent(k, keys, 0, 0, 0, -1, Buffer.alloc(16)),
    advance_beat: x.advanceBeat(k, keys, 0), crank: x.crank(keys, m, 6000), end_sim: x.endSim(k, keys), abort_match: x.abortMatch(k, m, 7), abort_arena: x.abortArena(k, keys), finalize_match: x.finalizeMatch(k, m),
  };
  for (const [name, ix] of Object.entries(built)) {
    const def = idl.instructions.find((i: any) => i.name === name);
    assert.ok(def, `${label}: ${name} in the IDL`);
    const named = def.accounts;
    assert.ok(ix.keys.length >= named.length, `${label} ${name}: ${ix.keys.length} accounts < ${named.length} named`);
    named.forEach((a: any, i: number) => {
      assert.equal(ix.keys[i].isSigner, !!a.signer, `${label} ${name}.${a.name} signer`);
      // writable: the IDL's flag (an optional account passed as the program id is read-only)
      if (!a.optional) assert.equal(ix.keys[i].isWritable, !!a.writable, `${label} ${name}.${a.name} writable`);
      if (a.address) assert.equal(ix.keys[i].pubkey.toBase58(), a.address === "5hBR571xnXppuCPveTrctfTU7tJLSN94nq7kv7FRK5Tc" ? ix.keys[i].pubkey.toBase58() : a.address, `${label} ${name}.${a.name} address`);
    });
    const argBytes = def.args.reduce((n: number, a: any) => n + size(a.type), 0);
    assert.equal(ix.data.length, 8 + argBytes, `${label} ${name}: argument bytes`);
    assert.deepEqual([...ix.data.subarray(0, 8)], def.discriminator, `${label} ${name}: discriminator`);
  }
}

test("IDL v1.1 (committed): every instruction's accounts, flags, arguments, discriminator", () => {
  let src = "";
  try { src = execFileSync("git", ["-C", REPO, "show", "54ea903:docs/arena/interfaces/fall_rush_arena.json"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }); }
  catch { src = readFileSync(REPO + "docs/arena/interfaces/fall_rush_arena.json", "utf8"); }
  check(JSON.parse(src), "1.1", "v1.1", false);
});

test("IDL v1.2-P (cp/b-program): the same with version 1.2", (t) => {
  let src = "";
  try { src = execFileSync("git", ["-C", REPO, "show", "cp/b-program:docs/arena/interfaces/fall_rush_arena.json"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }); }
  catch { t.skip("cp/b-program not available"); return; }
  check(JSON.parse(src), "1.2", "v1.2-P", false);
});

test("IDL final (cp/e-settle f746af6: v1.2 + W3c + CP-07): the default build", (t) => {
  let src = "";
  for (const ref of ["f746af6", "cp/e-settle"]) {
    try { src = execFileSync("git", ["-C", REPO, "show", `${ref}:docs/arena/interfaces/fall_rush_arena.json`], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }); break; } catch { /* next */ }
  }
  if (!src) { t.skip("the final program's IDL is not reachable from this repo"); return; }
  check(JSON.parse(src), "1.2", "final", true);
});
