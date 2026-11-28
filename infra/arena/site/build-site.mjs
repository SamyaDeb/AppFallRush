#!/usr/bin/env node
// FIN-07: builds the static site for https://app.fallrush.fun (served by infra/arena/Caddyfile; nothing is uploaded here).
//   /                       landing (infra/arena/site/landing): what the Arena is, the approved claims, links
//   /download/fall-rush-arena.apk (+ .sha256)   the Android app, its sha256 and size shown on the landing (computed here
//                           from the file; without --apk / with no file the landing says the app is not published yet)
//   /arena/index.html       the 3D Unity spectator (client-unity/Builds/WebGLSpectate); Caddy serves it for /arena/<rid>.
//                           Its assets stay at the root (/Build/*, /arena-bridge.js): the template loads them by absolute path
//   /2d/                    the 2D fallback (web/app/src/pages/arena/dist built with ARENA_BASE=/2d/); /chain/, /maps/ at the root
//   /arena-config.js        window.ArenaDefaults = { gateway, chain } (the spectator ignores ?ws= when it is set)
//   /skill/                 the agent skill docs (skills/fall-rush-agent: SKILL.md, reference/*.md)
//   node infra/arena/site/build-site.mjs --out <dir> [--gateway wss://app.fallrush.fun] [--chain devnet]
//        [--unity <dir>] [--twod <dir>] [--apk <file>] [--build <label>]
import { cpSync, existsSync, mkdirSync, rmSync, writeFileSync, readdirSync, statSync, readFileSync, openSync, readSync, closeSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url)), root = join(here, '../../..');
export const APP_ORIGIN = 'https://app.fallrush.fun';
export const APK_PATH = '/download/fall-rush-arena.apk';

const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);

/** FIN-07: the gateway the spectator may connect to: wss://app.fallrush.fun, or loopback ws(s) for a local test. */
export function checkGateway(g) {
  const m = /^(wss?):\/\/([^/?#@\s]+)$/.exec(g || '');
  if (!m) return '--gateway must be ws(s)://host[:port] with no path';
  const host = m[2].replace(/:\d+$/, '').replace(/^\[|\]$/g, '').toLowerCase();
  const loop = host === 'localhost' || host === '::1' || /^127\.\d+\.\d+\.\d+$/.test(host);
  if (/(^|\.)fallrush\.fun\.?$/.test(host) && !(m[1] === 'wss' && m[2].toLowerCase() === 'app.fallrush.fun')) return '--gateway: the only fallrush.fun host is wss://app.fallrush.fun (FIN-07)';
  if (m[1] === 'ws' && !loop) return '--gateway: ws:// only on loopback';
  return null;
}

/** sha256 + size of the APK, or null when there is none. Refuses a file that is not a zip (an APK is one). */
export function apkInfo(file) {
  if (!file || !existsSync(file)) return null;
  const fd = openSync(file, 'r'); const head = Buffer.alloc(4); readSync(fd, head, 0, 4, 0); closeSync(fd);
  if (head.toString('binary') !== 'PK\x03\x04') throw new Error(`${file} is not an APK (no zip header)`);
  const buf = readFileSync(file);
  return { sha256: createHash('sha256').update(buf).digest('hex'), size: buf.length };
}

export function apkBlock(info) {
  if (!info) {
    return `<div class="apk"><p>The Android app is not published yet. It will be here, with its sha256, once the release build is signed.</p>
      <div class="actions"><a class="btn" aria-disabled="true" id="apk-link">Download the Android app</a></div></div>`;
  }
  const mb = (info.size / 1048576).toFixed(1);
  return `<div class="apk"><p>Install the APK on an Android phone (allow installs from your browser when asked). Check the sha256 before installing.</p>
      <div class="actions"><a class="btn" id="apk-link" href="${APK_PATH}" download>Download the Android app</a></div>
      <dl><dt>File</dt><dd>fall-rush-arena.apk</dd><dt>Size</dt><dd id="apk-size">${mb} MB (${info.size} bytes)</dd><dt>sha256</dt><dd id="apk-sha256">${esc(info.sha256)}</dd></dl></div>`;
}

export function buildSite({ out, gateway = 'wss://app.fallrush.fun', chain = 'devnet', unity = join(root, 'client-unity/Builds/WebGLSpectate'), twod = join(root, 'web/app/src/pages/arena/dist'), apk = join(root, 'client-unity/Builds/Android/FallRushArena-release.apk'), build = 'dev', skill = join(root, 'skills/fall-rush-agent') }) {
  if (!out) throw new Error('--out is required');
  const g = checkGateway(gateway);
  if (g) throw new Error(g);
  if (chain && !['local', 'devnet'].includes(chain)) throw new Error('--chain must be local or devnet');
  if (!/^[A-Za-z0-9._-]{1,40}$/.test(build)) throw new Error('--build must be a short label');
  for (const [n, d] of [['unity', unity], ['2d', twod]]) if (!existsSync(join(d, 'index.html'))) throw new Error(`missing ${n} build: ${d}/index.html`);
  const info = apkInfo(apk);

  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  // 3D: everything at the root except its page, which moves to /arena/ (the template's assets are absolute paths)
  for (const f of readdirSync(unity)) {
    if (f === 'StreamingAssets' || f === 'index.html') continue; // the spectator fetches none of StreamingAssets
    cpSync(join(unity, f), join(out, f), { recursive: true });
  }
  mkdirSync(join(out, 'arena'), { recursive: true });
  cpSync(join(unity, 'index.html'), join(out, 'arena/index.html'));
  // 2D fallback under /2d/; the engine + map art it fetches by absolute path at the root
  mkdirSync(join(out, '2d'), { recursive: true });
  for (const f of readdirSync(twod)) {
    if (f === 'chain' || f === 'maps') cpSync(join(twod, f), join(out, f), { recursive: true });
    else cpSync(join(twod, f), join(out, '2d', f), { recursive: true });
  }
  writeFileSync(join(out, 'arena-config.js'), `window.ArenaDefaults = ${JSON.stringify({ gateway, chain })};\n`);
  // landing
  const page = readFileSync(join(here, 'landing/index.html'), 'utf8').replaceAll('{{BUILD}}', esc(build)).replace('{{APK_BLOCK}}', apkBlock(info));
  if (/\{\{[A-Z_]+\}\}/.test(page)) throw new Error('landing: unfilled placeholder');
  writeFileSync(join(out, 'index.html'), page);
  for (const f of ['landing.css', 'landing.js']) cpSync(join(here, 'landing', f), join(out, f));
  // APK
  if (info) {
    mkdirSync(join(out, 'download'), { recursive: true });
    cpSync(apk, join(out, APK_PATH));
    writeFileSync(join(out, APK_PATH + '.sha256'), `${info.sha256}  fall-rush-arena.apk\n`);
  }
  // agent skill docs
  mkdirSync(join(out, 'skill/reference'), { recursive: true });
  cpSync(join(skill, 'SKILL.md'), join(out, 'skill/SKILL.md'));
  for (const f of readdirSync(join(skill, 'reference'))) if (f.endsWith('.md')) cpSync(join(skill, 'reference', f), join(out, 'skill/reference', f));
  return { apk: info };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const a = process.argv.slice(2), opt = (k) => { const i = a.indexOf(k); return i >= 0 ? a[i + 1] : undefined; };
  const args = Object.fromEntries(['out', 'gateway', 'chain', 'unity', 'twod', 'apk', 'build'].map((k) => [k, opt('--' + k)]).filter(([, v]) => v !== undefined));
  try {
    const r = buildSite(args);
    let total = 0;
    const walk = (d) => { for (const f of readdirSync(d)) { const p = join(d, f); const s = statSync(p); if (s.isDirectory()) walk(p); else total += s.size; } };
    walk(args.out);
    console.log(`site → ${args.out}: ${(total / 1048576).toFixed(2)} MB; apk ${r.apk ? `${r.apk.size} B sha256 ${r.apk.sha256}` : 'not published (placeholder)'}`);
  } catch (e) {
    console.error(`build-site: ${e.message}`);
    process.exit(e.message.startsWith('missing') ? 1 : 2);
  }
}
