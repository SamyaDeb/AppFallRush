#!/usr/bin/env node
// T1 / T3 / T5 harness (doc 08 §9): serves the built spectator (web/app/src/pages/arena/dist) with the SAME headers the
// hosting config sets (deploy/_headers, deploy/nginx-arena.conf): CSP frame-ancestors as an HTTP header, text/html,
// SPA rewrite to index.html, CORS. A second origin serves a "Byte-like" parent page that iframes it at 1280×720, so the
// frame-ancestors check is real (a local parent origin is added to the list ONLY in this harness, via --parent-origin).
//
//   node tools/arena-frames/embed-test.mjs [--port 8840] [--parent-port 8841] [--ws ws://127.0.0.1:8797] [--world x]
//        [--dist <dir>]   (default web/app/src/pages/arena/dist)   [--blocked]  (parent origin NOT allowed: must refuse)
import { createServer } from 'node:http';
import { readFileSync, existsSync, statSync } from 'node:fs';
import { join, extname, dirname, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const args = process.argv.slice(2);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d; };
const here = dirname(fileURLToPath(import.meta.url));
const dist = opt('--dist', join(here, '../../web/app/src/pages/arena/dist'));
const port = +opt('--port', 8840), pport = +opt('--parent-port', 8841);
const ws = opt('--ws', 'ws://127.0.0.1:8797'), world = opt('--world', 'x');
const parentOrigin = `http://127.0.0.1:${pport}`;
// production list (deploy/_headers) + the local parent for this test only
const ANCESTORS = 'https://app.bytearena.fun https://bytearena.fun';
const csp = `frame-ancestors ${ANCESTORS}${args.includes('--blocked') ? '' : ' ' + parentOrigin}; connect-src 'self' blob: data: ${ws}`;
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.json': 'application/json', '.ttf': 'font/ttf', '.mapblob': 'application/octet-stream', '.data': 'application/octet-stream' };

createServer((req, res) => {
  const u = new URL(req.url, 'http://x');
  let p = normalize(decodeURIComponent(u.pathname)).replace(/^(\.\.[/\\])+/, '');
  let f = join(dist, p);
  // directory index, then the SPA rewrites of deploy/_redirects: /2d/* → /2d/index.html, everything else → /index.html
  if (f.startsWith(dist) && existsSync(f) && statSync(f).isDirectory() && existsSync(join(f, 'index.html'))) f = join(f, 'index.html');
  if (!f.startsWith(dist) || !existsSync(f) || statSync(f).isDirectory()) f = p.startsWith('/2d/') && existsSync(join(dist, '2d/index.html')) ? join(dist, '2d/index.html') : join(dist, 'index.html');
  const ext = extname(f);
  const h = { 'content-type': TYPES[ext] || 'application/octet-stream', 'access-control-allow-origin': '*', 'cache-control': ext === '.html' ? 'no-cache' : 'public, max-age=31536000, immutable' };
  if (ext === '.html') h['content-security-policy'] = csp;
  // Unity Brotli builds (3D): served pre-compressed
  if (f.endsWith('.br')) { h['content-encoding'] = 'br'; h['content-type'] = TYPES[extname(f.slice(0, -3))] || 'application/octet-stream'; if (f.includes('.wasm')) h['content-type'] = 'application/wasm'; }
  const body = readFileSync(f);
  h['content-length'] = String(body.length);
  res.writeHead(200, h);
  res.end(body);
}).listen(port, '127.0.0.1');

createServer((req, res) => {
  const q = new URL(req.url, 'http://x').searchParams;
  const src = `http://127.0.0.1:${port}/?ws=${encodeURIComponent(q.get('ws') || ws)}&world=${encodeURIComponent(q.get('world') || world)}${q.get('view') ? '&view=' + q.get('view') : ''}`;
  res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
  res.end(`<!doctype html><meta charset="utf-8"><title>Byte-like parent</title>
<style>body{margin:0;background:#111}iframe{border:0;width:1280px;height:720px;display:block}
#safe{position:fixed;left:${1280 * 0.75}px;top:${720 * 0.7}px;width:${1280 * 0.25}px;height:${720 * 0.3}px;outline:2px dashed #f0f;pointer-events:none}</style>
<iframe id="f" src="${src}" allow="autoplay"></iframe><div id="safe" title="Byte avatar + ticker safe zone (25% × 30%)"></div>`);
}).listen(pport, '127.0.0.1');
console.error(`embed-test: spectator on http://127.0.0.1:${port} (CSP: ${csp}); parent on ${parentOrigin}/?ws=…&world=…`);
