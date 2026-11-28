// docs/proof/a6/measure.mjs: node docs/proof/a6/measure.mjs "<json sizes>" "" "<json program ids>" (A6 sample, 2026-11-28)
// Read-only devnet sample: slot time, getLatestBlockhash latency, rent for the given sizes, fee for a 1-sig message,
// account presence of public program ids. Generic client (no custom headers).
const [base, er] = ["https://api.devnet.solana.com", "https://devnet-as.magicblock.app"];
const sizes = JSON.parse(process.argv[2] ?? "[]");
import { createRequire } from "node:module";
const w3 = createRequire(new URL("../../../tools/arena-bridge/package.json", import.meta.url))("@solana/web3.js");
const ids = JSON.parse(process.argv[4] ?? "[]");
let n = 0;
async function rpc(url, method, params = []) {
  const t0 = performance.now();
  const r = await fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id: ++n, method, params }) });
  const j = await r.json();
  if (j.error) throw new Error(`${method}: ${JSON.stringify(j.error)}`);
  return { v: j.result, ms: performance.now() - t0 };
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const q = (a, p) => { const s = [...a].sort((x, y) => x - y); return s[Math.min(s.length - 1, Math.floor(p * s.length))]; };
const out = { at: new Date().toISOString() };
for (const [name, url] of [["devnet", base], ["devnet-as", er]]) {
  const a = await rpc(url, "getSlot", [{ commitment: "processed" }]); const ta = Date.now();
  const lat = [];
  for (let i = 0; i < 10; i++) { lat.push((await rpc(url, "getLatestBlockhash", [{ commitment: "confirmed" }])).ms); await sleep(500); }
  await sleep(Math.max(0, 20_000 - (Date.now() - ta)));
  const b = await rpc(url, "getSlot", [{ commitment: "processed" }]); const tb = Date.now();
  const bh = (await rpc(url, "getLatestBlockhash", [{ commitment: "confirmed" }])).v;
  const slot = (await rpc(url, "getSlot", [{ commitment: "confirmed" }])).v;
  out[name] = { slots: b.v - a.v, seconds: (tb - ta) / 1000, slotMs: +((tb - ta) / (b.v - a.v)).toFixed(2), blockhashMs: { p50: +q(lat, 0.5).toFixed(0), p95: +q(lat, 0.95).toFixed(0), max: +Math.max(...lat).toFixed(0) }, validBlocksAhead: bh.value.lastValidBlockHeight - bh.context.slot, slotNow: slot };
}
out.rent = {};
for (const s of sizes) out.rent[s] = (await rpc(base, "getMinimumBalanceForRentExemption", [s])).v;
{
  const bh = (await rpc(base, "getLatestBlockhash", [{ commitment: "confirmed" }])).v.value.blockhash;
  const k = w3.Keypair.generate().publicKey; // throwaway public key: the message is never signed or sent
  const one = new w3.Transaction({ feePayer: k, recentBlockhash: bh }).add(w3.SystemProgram.transfer({ fromPubkey: k, toPubkey: k, lamports: 1 }));
  out.feeForMessage1Sig = (await rpc(base, "getFeeForMessage", [one.compileMessage().serialize().toString("base64"), { commitment: "confirmed" }])).v.value;
}
out.accounts = {};
for (const id of ids) { const v = (await rpc(base, "getAccountInfo", [id, { encoding: "base64", dataSlice: { offset: 0, length: 0 } }])).v.value; out.accounts[id] = v ? { owner: v.owner, executable: v.executable, space: v.space ?? null } : null; }
console.log(JSON.stringify(out, null, 1));
