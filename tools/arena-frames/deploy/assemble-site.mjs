#!/usr/bin/env node
// Assembles the hosted spectator site (nothing is uploaded here; deploying needs Akash's OK):
//   /            the 3D Unity build (client-unity/Builds/WebGLSpectate: index.html, Build/, arena-bridge.js)
//   /2d/         the 2D fallback (web/app/src/pages/arena/dist built with ARENA_BASE=/2d/)
//   /chain/, /maps/   rush_core.wasm + map art the 2D page fetches by absolute path
//   /arena-config.js  the default gateway (window.ArenaDefaults.gateway), e.g. wss://arena.<domain>
//   _headers (Cloudflare Pages; CSP connect-src = the gateway); nginx-arena.conf for a server
//   node tools/arena-frames/deploy/assemble-site.mjs --gateway wss://arena.example --out <dir> [--unity <dir>] [--twod <dir>]
import { cpSync, existsSync, mkdirSync, rmSync, writeFileSync, readdirSync, statSync, readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
const here = dirname(fileURLToPath(import.meta.url)), root = join(here, '../../..');
const a = process.argv.slice(2), opt = (k, d) => { const i = a.indexOf(k); return i >= 0 ? a[i + 1] : d; };
const out = opt('--out'), gateway = opt('--gateway'), chain = opt('--chain', ''); // --chain local|devnet ('' = Solana mainnet wording)
const unity = opt('--unity', join(root, 'client-unity/Builds/WebGLSpectate'));
const twod = opt('--twod', join(root, 'web/app/src/pages/arena/dist'));
if (!out || !gateway) { console.error('usage: assemble-site.mjs --gateway wss://… --out <dir> [--unity dir] [--twod dir]'); process.exit(2); }
if (!/^wss?:\/\/[^/]+$/.test(gateway)) { console.error('--gateway must be ws(s)://host[:port] with no path'); process.exit(2); }
if (chain && !['local', 'devnet'].includes(chain)) { console.error('--chain must be local or devnet'); process.exit(2); }
for (const [n, d] of [['unity', unity], ['2d', twod]]) if (!existsSync(join(d, 'index.html'))) { console.error(`missing ${n} build: ${d}/index.html`); process.exit(1); }
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
cpSync(unity, out, { recursive: true });
rmSync(join(out, 'StreamingAssets'), { recursive: true, force: true }); // the spectator fetches none of it
mkdirSync(join(out, '2d'), { recursive: true });
for (const f of readdirSync(twod)) {
  if (f === 'chain' || f === 'maps') cpSync(join(twod, f), join(out, f), { recursive: true });
  else cpSync(join(twod, f), join(out, '2d', f), { recursive: true });
}
writeFileSync(join(out, 'arena-config.js'), `window.ArenaDefaults = ${JSON.stringify({ gateway, chain })};\n`);
// _headers with the gateway in connect-src (the page can only talk to this deploy's gateway); no _redirects (see _headers)
writeFileSync(join(out, '_headers'), readFileSync(join(here, '_headers'), 'utf8').replaceAll('GATEWAY_ORIGIN', gateway));
let total = 0; const sizes = {};
const walk = (d) => { for (const f of readdirSync(d)) { const p = join(d, f); const s = statSync(p); if (s.isDirectory()) walk(p); else { total += s.size; if (p.includes('/Build/')) sizes[f] = s.size; } } };
walk(out);
console.log(`site → ${out}: ${(total / 1048576).toFixed(2)} MB total; Build/:`, Object.fromEntries(Object.entries(sizes).map(([k, v]) => [k, (v / 1048576).toFixed(2) + ' MB'])));
