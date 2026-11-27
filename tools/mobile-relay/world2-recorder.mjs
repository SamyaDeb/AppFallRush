#!/usr/bin/env node
// world2-recorder.mjs (A11 N1–N4 A/B, MD-19): chain truth for the phone's input quality. Finds the program's World
// accounts on the LOCAL rollup (getProgramAccounts, WorldAcc discriminator; retried until one exists), subscribes to each
// (accountSubscribe) and appends every new (tick, part) in the keeper daemon's format (tools/keeper/daemon.ts):
//   [u32 tick][u8 part][u16 len][80 B WorldAcc header @128..208][World bytes]
// One file per World account AND match serial (<world>.<serial hex>.world2.bin): tools/fullchain/input-health.py stops
// at the first serial change, so a file never mixes the pre-match arena with the match.
//   node tools/mobile-relay/world2-recorder.mjs --http http://localhost:7799 --ws ws://localhost:7800 --program <id> --out <dir>
// Guards (hard rule 1): loopback rollup only; never the live program.
import { appendFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';

const LIVE = '4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4';
const DISC = Buffer.from('0e2efbf44a7086c5', 'hex'); // WorldAcc (chain-local-arena.json world.magicHex)
const arg = (k, d) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : d; };
const http = arg('--http', 'http://localhost:7799'), ws = arg('--ws', 'ws://localhost:7800');
const program = arg('--program'), out = arg('--out');
const die = (m) => { console.error('[world2] ' + m); process.exit(2); };
if (!program || !out) die('usage: --http <http://localhost:…> --ws <ws://localhost:…> --program <id> --out <dir>');
if (program === LIVE) die('refused: the live program');
for (const u of [http, ws])
  if (!['localhost', '127.0.0.1', '[::1]'].includes(new URL(u).hostname)) die('refused: not a loopback rollup: ' + u);
if (typeof WebSocket !== 'function') die('needs Node ≥ 22 (global WebSocket)');
mkdirSync(out, { recursive: true });

const A = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
const b58 = (buf) => {
  let n = BigInt('0x' + (buf.toString('hex') || '0')), s = '';
  while (n > 0n) { s = A[Number(n % 58n)] + s; n /= 58n; }
  for (const b of buf) { if (b) break; s = '1' + s; }
  return s;
};

async function findWorlds() {
  const body = { jsonrpc: '2.0', id: 1, method: 'getProgramAccounts', params: [program,
    { encoding: 'base64', commitment: 'processed', dataSlice: { offset: 0, length: 8 }, filters: [{ memcmp: { offset: 0, bytes: b58(DISC) } }] }] };
  const r = await (await fetch(http, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), redirect: 'error' })).json();
  if (r.error) throw new Error(JSON.stringify(r.error));
  return r.result.map((a) => a.pubkey);
}

const last = new Map(), count = new Map();
function record(key, d) {
  if (d.length < 208 || !d.subarray(0, 8).equals(DISC)) return;
  const tick = d.readUInt32LE(128), len = d.readUInt32LE(132), part = d[136];
  if (208 + len > d.length) return;
  const k = `${tick}:${part}`;
  if (last.get(key) === k) return;
  last.set(key, k);
  const serial = d.subarray(194, 198).toString('hex'); // header @66..70 (input-health.py's serial)
  const h = Buffer.alloc(7); h.writeUInt32LE(tick, 0); h[4] = part; h.writeUInt16LE(len, 5);
  appendFileSync(join(out, `${key}.${serial}.world2.bin`), Buffer.concat([h, d.subarray(128, 208), d.subarray(208, 208 + len)]));
  const c = (count.get(key) ?? 0) + 1; count.set(key, c);
  if (c % 600 === 1) console.log(`[world2] ${key.slice(0, 8)}… serial ${serial} tick ${tick} part ${part} lead ${d[198]} records ${c}`);
}

let worlds = [];
for (let i = 0; i < 120 && worlds.length === 0; i++) {
  try { worlds = await findWorlds(); } catch (e) { if (i % 10 === 0) console.log('[world2] getProgramAccounts: ' + e.message); }
  if (!worlds.length) await new Promise((r) => setTimeout(r, 1000));
}
if (!worlds.length) die('no World account of ' + program + ' on ' + http);
const sock = new WebSocket(ws), subs = new Map();
sock.onopen = () => worlds.forEach((w, i) => sock.send(JSON.stringify({ jsonrpc: '2.0', id: i + 1, method: 'accountSubscribe',
  params: [w, { encoding: 'base64', commitment: 'processed' }] })));
sock.onmessage = (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id) {
    if (m.error) die('accountSubscribe: ' + JSON.stringify(m.error));
    subs.set(m.result, worlds[m.id - 1]);
    console.log(`[world2] recording ${worlds[m.id - 1]} (sub ${m.result}) on ${ws}`);
    return;
  }
  const key = subs.get(m.params?.subscription), v = m.params?.result?.value;
  if (key && v) record(key, Buffer.from(v.data[0], 'base64'));
};
sock.onerror = (e) => die('socket: ' + (e.message ?? e.type));
sock.onclose = () => { console.log('[world2] closed'); process.exit(0); };
for (const s of ['SIGINT', 'SIGTERM']) process.on(s, () => { sock.close(); process.exit(0); });
