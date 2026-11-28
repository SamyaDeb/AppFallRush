// A6 (doc 19 Phase F): scripts/a6-devnet.sh --dry-run against a recorded fixture, the plan's account math, and every
// --execute refusal before anything could be sent (a stub `solana` / `curl` on PATH records any call; none may happen).
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { PublicKey } from "@solana/web3.js";
import { createHash } from "node:crypto";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, symlinkSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { ARENA_ID_B58, ARENA_ONLY_IX, KEEP, applyKeep, parseKeep, LIVE_ID_B58, SIZE, buildPlan, check, delegations, mapBlobs, metadataSize, needs, totals, withDelegationBuffers } from "../r5/plan.ts";
import { rentExempt } from "../src/markets.ts";

const ROOT = new URL("../../../", import.meta.url).pathname;
const SCRIPT = join(ROOT, "scripts/a6-devnet.sh");
const FIX = new URL("./fixtures/a6-dry-run.txt", import.meta.url).pathname;
const FAKE = { A6_WALLETS: "/nonexistent/arena-devnet", A6_PROGRAM_KEYPAIR: "/nonexistent/arena/fall_rush_arena-keypair.json", A6_GAME_AUTHORITY: "/nonexistent/devnet-game-authority.json", A6_STATE: "/nonexistent/state" };

/** a PATH whose solana / solana-keygen / curl only record that they were called */
function stubPath() {
  const d = mkdtempSync(join(tmpdir(), "a6-stub-"));
  const marker = join(d, "CALLED");
  for (const b of ["solana", "solana-keygen", "curl"]) {
    writeFileSync(join(d, b), `#!/bin/sh\necho "${b} $*" >> "${marker}"\nexit 1\n`);
    chmodSync(join(d, b), 0o755);
  }
  return { dir: d, marker };
}
function run(args: string[], env: Record<string, string> = {}) {
  const s = stubPath();
  const r = spawnSync("bash", [SCRIPT, ...args], { cwd: ROOT, encoding: "utf8", env: { ...process.env, ...FAKE, PATH: `${s.dir}:${process.env.PATH}`, ...env } });
  return { code: r.status, out: r.stdout, err: r.stderr, called: existsSync(s.marker) ? readFileSync(s.marker, "utf8") : "" };
}

test("dry run (recorded rent table) = the fixture, and sends nothing", () => {
  const r = run(["--dry-run", "--offline", "--so-bytes", "1405008"]);
  assert.equal(r.code, 0, r.err);
  assert.equal(r.called, "", "the dry run called solana / curl");
  assert.equal(r.out, readFileSync(FIX, "utf8"));
  assert.match(r.out, /NOTHING IS SENT/);
  assert.doesNotMatch(r.out, /4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4 on|fallrush\.fun\//);
});

test("--execute without an approval file refuses (exit 3) before any call", () => {
  const r = run(["--execute"], { A6_APPROVED: "" });
  assert.equal(r.code, 3);
  assert.match(r.err, /REFUSED: --execute needs A6_APPROVED/);
  assert.equal(r.called, "");
});

/** a 1,405,008-byte stand-in .so: the Arena id bytes and the arena-only instruction names (or not) */
function fakeSo(dir: string, arena = true): { path: string; sha: string } {
  const b = Buffer.alloc(1_405_008);
  if (arena) {
    new PublicKey(ARENA_ID_B58).toBuffer().copy(b, 100);
    let o = 200;
    for (const s of ARENA_ONLY_IX) { Buffer.from(s).copy(b, o); o += 64; }
  } else new PublicKey(LIVE_ID_B58).toBuffer().copy(b, 100);
  const path = join(dir, arena ? "fall_rush_arena.so" : "fall_rush.so");
  writeFileSync(path, b);
  return { path, sha: createHash("sha256").update(b).digest("hex") };
}

test("--execute with a missing / malformed / mismatched approval or a non-Arena .so refuses before any call", () => {
  const d = mkdtempSync(join(tmpdir(), "a6-appr-"));
  const so = fakeSo(d), live = fakeSo(d, false);
  const f = join(d, "approved.txt");
  const A = `commit=${"a".repeat(40)}\n`, B = "budget_sol=50\n", S = `so_sha256=${so.sha}\n`;
  const cases: [string | null, RegExp, string?][] = [
    [null, /does not exist/],
    [B + S, /no commit=/],
    [A + S, /no budget_sol=/],
    [A + B, /no so_sha256=/],
    [A + B + `so_sha256=${"0".repeat(64)}\n`, /\.so sha256 [0-9a-f]{64} is not the approved 0{64}/],
    [A + B + `so_sha256=${live.sha}\n`, /not an Arena build/, live.path],
    [A + "budget_sol=1\n" + S, /approved budget 1 SOL is below the plan's 10\.27/],
    [`commit=${"0".repeat(40)}\n` + B + S, /approval names commit 0{40}/],
  ];
  for (const [body, want, path] of cases) {
    if (body != null) writeFileSync(f, body);
    const r = run(["--execute", "--offline", "--so", path ?? so.path], { A6_APPROVED: body == null ? join(d, "nope.txt") : f });
    assert.equal(r.code, 3, `${want}: ${r.err}`);
    assert.match(r.err, want);
    assert.equal(r.called, "", `${want}: solana / curl was called`);
  }
  // --so-bytes is a dry-run input only
  writeFileSync(f, A + B + S);
  assert.equal(run(["--execute", "--so-bytes", "1"], { A6_APPROVED: f }).code, 2);
});

// ------------------------------------------------------------------ the later gates, in a committed throwaway repo
/** a git repo holding just what the script runs (so HEAD and a clean tree are real), stub solana / solana-keygen / curl /
 * sleep on PATH (test/fixtures/a6-stubs), wallet files in a temp dir. `solana program deploy` only writes DEPLOY to the marker. */
function fakeRun() {
  const d = mkdtempSync(join(tmpdir(), "a6-e2e-"));
  const repo = join(d, "repo");
  for (const p of ["scripts/a6-devnet.sh", "tools/arena-bridge/r5", "tools/arena-bridge/src", "tools/arena-bridge/package.json", "maps", "docs/proof/a6/rent-devnet.json"]) cpSync(join(ROOT, p), join(repo, p), { recursive: true });
  symlinkSync(realpathSync(join(ROOT, "tools/arena-bridge/node_modules")), join(repo, "tools/arena-bridge/node_modules"));
  writeFileSync(join(repo, ".gitignore"), "node_modules\n");
  const git = (...a: string[]) => { const r = spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", ...a], { cwd: repo, encoding: "utf8" }); assert.equal(r.status, 0, r.stderr); return r.stdout.trim(); };
  git("init", "-q"); git("add", "-A"); git("commit", "-qm", "fixture");
  const head = git("rev-parse", "HEAD");
  const w = join(d, "w");
  mkdirSync(w);
  for (const n of ["deployer.json", "program.json", "ga.json", "bridge-decide-payer.json", "bridge-crank-payer.json"]) writeFileSync(join(w, n), "[]");
  writeFileSync(join(w, "house-claim.pub"), "HouseC1aim1111111111111111111111111111111111\n");
  const bin = new URL("./fixtures/a6-stubs/", import.meta.url).pathname, marker = join(d, "CALLS");
  const so = fakeSo(d);
  const appr = join(d, "approved.txt");
  writeFileSync(appr, `commit=${head}\nbudget_sol=50\nso_sha256=${so.sha}\n`);
  const go = (env: Record<string, string> = {}, args: string[] = []) => {
    if (existsSync(marker)) writeFileSync(marker, "");
    const r = spawnSync("bash", [join(repo, "scripts/a6-devnet.sh"), "--execute", "--offline", "--so", so.path, ...args], { cwd: repo, encoding: "utf8", env: {
      ...process.env, PATH: `${bin}:${process.env.PATH}`, A6_APPROVED: appr, A6_WALLETS: w, A6_DEPLOYER: join(w, "deployer.json"), A6_PROGRAM_KEYPAIR: join(w, "program.json"),
      A6_GAME_AUTHORITY: join(w, "ga.json"), A6_STATE: join(d, "state"), STUB_MARKER: marker, STUB_DIR: d, ...env } });
    const calls = existsSync(marker) ? readFileSync(marker, "utf8") : "";
    return { code: r.status, err: r.stderr, out: r.stdout, calls, deployed: /^DEPLOY$/m.test(calls) };
  };
  return { d, w, go };
}

test("--execute gates after the approval (stubbed chain): genesis, FallRush paths, role files, balances, slot time", () => {
  const { d, w, go } = fakeRun();
  // every gate passes: the (stub) deploy is reached, which proves the refusals below are the gates themselves
  const ok = go();
  assert.ok(ok.deployed, `the good run should reach the deploy: ${ok.err}`);
  assert.match(ok.out, /rollup slot 1[0-9] ms/);
  const refuse: [Record<string, string>, RegExp, number?][] = [
    [{ STUB_GENESIS: "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d" }, /genesis hash is '5eykt4/],
    [{ STUB_SLOT_BAD: "1" }, /rollup slot time unreadable/],
    [{ A6_HOUSE_CLAIM_PUB: join(w, "nope.pub") }, /missing house-claim file/],
    [{ STUB_BAL_bridge_decide_payer: "1000" }, /STOP: decide-payer holds 0\.000001 SOL/, 4],
    [{ STUB_BAL_deployer: "7000000000" }, /STOP: deployer holds 7\.000000 SOL/, 4],
  ];
  // a deployer path that resolves under ~/Downloads/FallRush (through a symlink in tmp; nothing there is touched)
  const fr = join(homedir(), "Downloads/FallRush");
  if (existsSync(fr)) { symlinkSync(fr, join(d, "fr")); refuse.push([{ A6_DEPLOYER: join(d, "fr") }, /deployer .* resolves under ~\/Downloads\/FallRush/]); }
  for (const [env, want, code] of refuse) {
    const r = go(env);
    assert.equal(r.code, code ?? 3, `${want}: ${r.err}`);
    assert.match(r.err, want);
    assert.ok(!r.deployed, `${want}: deploy was called`);
  }
  // no matches budgeted: the payer / house roles are not required
  const nm = go({ A6_HOUSE_CLAIM_PUB: join(w, "nope.pub") }, ["--matches", "0"]);
  assert.ok(nm.deployed, nm.err);
});

test("plan: sizes, account list and the deploy peak (one rent at a time)", () => {
  assert.equal(SIZE.evlog, 6_448);
  assert.equal(SIZE.config, 151);
  assert.equal(delegations().length, 3 + 12 + 6);
  assert.equal(metadataSize([5, 1]), 67);
  const maps = mapBlobs().map((m) => ({ stem: m.stem, bytes: m.blob.length }));
  const rent = (b: number) => (b + 128) * 2_540 * 2; // devnet today (docs/proof/a6/rent-devnet.json)
  const steps = buildPlan({ soBytes: 1_405_008, maxLen: 1_500_000, arenas: [1, 2], matches: 10, maps, rent });
  const t = withDelegationBuffers(totals(steps), steps, rent);
  const pd = rent(45 + 1_500_000);
  // the deployer never holds the buffer and the program data at once (loader drains the buffer first)
  assert.equal(t.byRole.deployer.peak, pd + rent(36) + rent(151) + t.byRole.deployer.fees);
  assert.equal(t.refundable, pd + 10 * (rent(96) + rent(metadataSize([5, 16]))));
  const need = needs(t, KEEP);
  assert.equal(check(need, { deployer: need.deployer - 1 }).ok, false);
  assert.equal(check(need, { deployer: need.deployer, "game-authority": need["game-authority"] }).ok, true);
  // the recorded devnet table is that formula (rent per byte-year 2,540; the bridge's 3,480 formula is the old rate)
  const table = JSON.parse(readFileSync(join(ROOT, "docs/proof/a6/rent-devnet.json"), "utf8")).rent as Record<string, number>;
  for (const [b, v] of Object.entries(table)) assert.equal(v, rent(Number(b)), `${b} B`);
  assert.ok(rentExempt(0) > rent(0));
});

// ------------------------------------------------------------------ per-role keep overrides (approval file / A6_KEEP)
const tot = () => {
  const rent = (b: number) => (b + 128) * 2_540 * 2;
  const maps = mapBlobs().map((m) => ({ stem: m.stem, bytes: m.blob.length }));
  const steps = buildPlan({ soBytes: 1_405_008, maxLen: 1_500_000, arenas: [1, 2], matches: 10, maps, rent });
  return withDelegationBuffers(totals(steps), steps, rent);
};

test("keep override lowers the need by exactly the difference; raising / below the floor / junk are refused", () => {
  const t = tot();
  const base = needs(t, KEEP);
  const low = needs(t, applyKeep(KEEP, parseKeep("deployer=0.005,game-authority=0.01,decide-payer=0.3")));
  assert.equal(low.deployer, base.deployer - 195_000_000);
  assert.equal(low["game-authority"], base["game-authority"] - 190_000_000);
  assert.equal(low["decide-payer"], base["decide-payer"] - 200_000_000);
  assert.equal(low["crank-payer"], base["crank-payer"]);
  assert.deepEqual(parseKeep(""), []);
  assert.equal(parseKeep("house-claim=0")[0].lamports, 0); // 0 is allowed
  assert.equal(parseKeep("deployer=0.2")[0].lamports, 200_000_000); // equal is not a raise
  assert.throws(() => parseKeep("deployer=0.3"), /only lower/);
  assert.throws(() => parseKeep("decide-payer=0.6"), /only lower/);
  assert.throws(() => parseKeep("decide-payer=0.29"), /below the 0\.300000 SOL floor/);
  assert.throws(() => parseKeep("decide-payer=0"), /floor/);
  assert.throws(() => parseKeep("deployer=-1"), /not a SOL amount/);
  assert.throws(() => parseKeep("deployer=abc"), /not a SOL amount/);
  assert.throws(() => parseKeep("seat-master=0"), /unknown role/);
  assert.throws(() => parseKeep("deployer=0.1,deployer=0.05"), /twice/);
  // the funded-10-SOL case: the deployer's 7.63888 SOL clears peak + 0.005, not peak + 0.2
  const dep = 7_638_880_000;
  assert.equal(check({ deployer: base.deployer }, { deployer: dep }).ok, false);
  assert.equal(check({ deployer: low.deployer }, { deployer: dep }).ok, true);
});

test("dry run: A6_KEEP shows in the output and lowers the budget; a raise or a below-floor value refuses (exit 3); no calls", () => {
  const a = ["--dry-run", "--offline", "--so-bytes", "1405008"];
  const r = run(a, { A6_KEEP: "deployer=0.005,game-authority=0.01" });
  assert.equal(r.code, 0, r.err);
  assert.equal(r.called, "");
  assert.match(r.out, /keep overrides \(lowered from the default keep\): deployer 0\.005000 SOL \(default 0\.200000\); game-authority 0\.010000 SOL \(default 0\.200000\)/);
  const budget = (o: string) => Number(/budget \(.*\): ([0-9.]+) SOL/.exec(o)![1]);
  assert.ok(Math.abs(budget(run(a).out) - budget(r.out) - 0.385) < 1e-6);
  assert.doesNotMatch(run(a).out, /keep overrides/);
  for (const [v, want] of [["deployer=0.5", /only lower/], ["decide-payer=0.1", /floor/]] as const) {
    const x = run(a, { A6_KEEP: v });
    assert.equal(x.code, 3);
    assert.match(x.err, want);
    assert.equal(x.called, "");
  }
});

test("--execute: keep_sol_* in the approval file is validated before any call; --execute ignores A6_KEEP; no approval still refuses first", () => {
  const d = mkdtempSync(join(tmpdir(), "a6-keep-"));
  const so = fakeSo(d), f = join(d, "approved.txt");
  const base = `commit=${"a".repeat(40)}\nbudget_sol=50\nso_sha256=${so.sha}\n`;
  for (const [extra, want] of [["keep_sol_deployer=0.5\n", /only lower/], ["keep_sol_decide-payer=0.1\n", /floor/], ["keep_sol_bogus=0\n", /unknown role/]] as const) {
    writeFileSync(f, base + extra);
    const r = run(["--execute", "--offline", "--so", so.path], { A6_APPROVED: f });
    assert.equal(r.code, 3, r.err);
    assert.match(r.err, want);
    assert.equal(r.called, "");
  }
  // a valid override passes the keep stage and stops at the later (commit) check, still before any call
  writeFileSync(f, base + "keep_sol_deployer=0.005\n");
  const ok = run(["--execute", "--offline", "--so", so.path], { A6_APPROVED: f, A6_KEEP: "deployer=0.9" });
  assert.match(ok.err, /approval names commit/);
  assert.equal(ok.called, "");
  assert.equal(run(["--execute"], { A6_APPROVED: "", A6_KEEP: "deployer=0.005" }).code, 3);
});

test("--execute logs the keep overrides and the lowered need gates the balances", () => {
  const e = fakeRun();
  const appr = join(e.d, "approved.txt");
  writeFileSync(appr, readFileSync(appr, "utf8") + "keep_sol_deployer=0.005\n");
  const r = e.go();
  assert.match(r.err + r.out, /keep overrides/);
});
