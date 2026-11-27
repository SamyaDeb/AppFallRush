// Entry point.
//   node src/main.ts               the bridge against the local MagicBlock stack (env: see app.ts startFromEnv)
//   node src/main.ts --emulator    the bridge over the in-process chain emulator (contract suite, demos); env:
//     ARENA_BRIDGE_TOKEN (required), ARENA_BRIDGE_PORT (8791), ARENA_BRIDGE_DATA (a temp dir), EMU_RPC_PORT (serve the
//     emulator's JSON-RPC too, e.g. for the gateway's ARENA_ER_RPC_URL), ARENA_PROGRAM_VERSION (1.1 | 1.2)
import { mkdtempSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startEmulated, startFromEnv } from "./app.ts";

const emulated = process.argv.includes("--emulator");
const stack = emulated
  ? await startEmulated({
      token: process.env.ARENA_BRIDGE_TOKEN ?? "", port: Number(process.env.ARENA_BRIDGE_PORT ?? 8791),
      dataDir: process.env.ARENA_BRIDGE_DATA ?? mkdtempSync(join(tmpdir(), "arena-bridge-")), gateway: process.env.ARENA_GATEWAY_URL ?? null,
      version: (process.env.ARENA_PROGRAM_VERSION as "1.1" | "1.2") ?? "1.2", quiet: process.env.QUIET === "1",
      // a larger pool than the local stack's 2: the contract suite runs its tests back to back
      cfg: { w3c: process.env.ARENA_JOIN_LEGACY !== "1" },
      arenaIds: Array.from({ length: Number(process.env.EMU_ARENAS ?? 8) }, (_, i) => 5 + i),
    })
  : await startFromEnv();
if (emulated && process.env.EMU_RPC_PORT) {
  const emu = stack.emu!;
  createServer((rq, rs) => {
    let s = "";
    rq.on("data", (c) => (s += c));
    rq.on("end", async () => { const out = await emu.http(JSON.parse(s || "{}")); rs.writeHead(200, { "content-type": "application/json" }); rs.end(JSON.stringify(out)); });
  }).listen(Number(process.env.EMU_RPC_PORT), "127.0.0.1");
}
const bye = async () => { await stack.stop(); process.exit(0); };
process.on("SIGINT", bye);
process.on("SIGTERM", bye);
