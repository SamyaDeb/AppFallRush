// A6 / Phase F step 3: the bridge's ARENA_NET=devnet switch. Static checks (devnetProblems), the genesis-hash check
// over a stubbed transport, and startFromEnv refusing before it opens anything. No network, no keys.
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, symlinkSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { DEVNET_GENESIS, LIVE_PROGRAM_ID, checkDevnetGenesis, devnetProblems, startFromEnv } from "../src/app.ts";
import { Rpc } from "../src/rpc.ts";

const OK = {
  BASE_RPC_URL: "https://api.devnet.solana.com", ER_RPC_URL: "https://devnet-as.magicblock.app",
  ARENA_PROGRAM_ID: "7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4", ARENA_IDS: "1,2",
  ER_VALIDATOR: "MAS1Dt9qreoRMQ14YQuhg8UTZMMzDdKhmkZMECCzk57", VRF_QUEUE: "5hBR571xnXppuCPveTrctfTU7tJLSN94nq7kv7FRK5Tc",
  ARENA_AUTHORITY_KEYPAIR: "/etc/arena/keys/game-authority.json", BRIDGE_DECIDE_PAYER_KEYPAIR: "/etc/arena/keys/d.json",
  BRIDGE_CRANK_PAYER_KEYPAIR: "/etc/arena/keys/c.json", ARENA_SEAT_MASTER_FILE: "/etc/arena/keys/seat-master.env", ARENA_BRIDGE_DATA: "/var/lib/arena/bridge",
};

test("devnet switch: a complete devnet env passes; each unsafe setting is named", () => {
  assert.deepEqual(devnetProblems(OK), []);
  const bad: [Record<string, string | undefined>, RegExp][] = [
    [{ BASE_RPC_URL: undefined }, /BASE_RPC_URL must be set/],
    [{ ARENA_AUTHORITY_KEYPAIR: undefined }, /ARENA_AUTHORITY_KEYPAIR must be set/],
    [{ BASE_RPC_URL: "http://localhost:8899" }, /local stack/],
    [{ ER_RPC_URL: "http://127.0.0.1:7799" }, /local stack/],
    [{ BASE_RPC_URL: "https://api.mainnet-beta.solana.com" }, /mainnet/],
    [{ CRANK_ER_RPC_URL: "https://rpc.fallrush.fun" }, /fallrush\.fun/],
    [{ ER_RPC_URL: "https://app.fallrush.fun" }, /fallrush\.fun/], // FIN-07: our host serves no RPC
    [{ ARENA_PROGRAM_ID: LIVE_PROGRAM_ID }, /live program/],
    [{ ER_VALIDATOR: "mAGicPQYBMvcYveUZA5F5UNNwyHvfYh5xkLS2Fr1mev" }, /local stack's validator/],
    [{ VRF_QUEUE: "Sc9MJUngNbQXSXGP3F67KvKwVnhaYn6kcioxXNVowYT" }, /local test queue/],
    [{ ARENA_BRIDGE_DEV: "1" }, /dev keys/],
  ];
  for (const [patch, want] of bad) assert.match(devnetProblems({ ...OK, ...patch }).join("; "), want);
});

test("devnet switch: a key path that resolves under ~/Downloads/FallRush is refused (symlink resolved)", () => {
  const d = mkdtempSync(join(tmpdir(), "a6-real-"));
  const target = join(homedir(), "Downloads/FallRush");
  // a symlink pointing into the FallRush tree (not created there: only the link lives in tmp)
  const link = join(d, "keys");
  try { symlinkSync(target, link); } catch { return; }
  const p = devnetProblems({ ...OK, ARENA_AUTHORITY_KEYPAIR: join(link, ".") });
  assert.match(p.join("; "), /resolves under ~\/Downloads\/FallRush/);
  mkdirSync(join(d, "ok"));
  assert.deepEqual(devnetProblems({ ...OK, ARENA_AUTHORITY_KEYPAIR: join(d, "ok") }), []);
});

test("devnet switch: the base RPC's genesis hash must be devnet's", async () => {
  const rpc = (g: string) => new Rpc(async (m) => { assert.equal(m, "getGenesisHash"); return g; }, "stub");
  await checkDevnetGenesis(rpc(DEVNET_GENESIS));
  await assert.rejects(checkDevnetGenesis(rpc("5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d")), /not devnet's/);
});

test("startFromEnv: ARENA_NET=devnet with a missing setting / unknown nets refuse before opening anything", async () => {
  const none = join(mkdtempSync(join(tmpdir(), "a6-env-")), "none.env");
  await assert.rejects(startFromEnv({ ARENA_BRIDGE_ENV_FILE: none, ARENA_NET: "devnet", ...OK, BASE_RPC_URL: undefined }), /ARENA_NET=devnet refused: BASE_RPC_URL must be set/);
  await assert.rejects(startFromEnv({ ARENA_BRIDGE_ENV_FILE: none, ARENA_NET: "mainnet" }), /ARENA_NET: local \| devnet/);
});
