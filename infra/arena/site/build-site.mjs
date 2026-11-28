#!/usr/bin/env node
// FIN-07: builds the static site for https://app.fallrush.fun (served by infra/arena/Caddyfile; nothing is uploaded here).
//   /                       the main game's landing (web/site, the page fallrush.fun shows), built with
//                           VITE_APP_DOWNLOAD_URL: its navbar adds "Download the app" (the APK, or /download/ without one).
//                           Play / Live stay on https://fallrush.fun. --landing <dir> takes a prebuilt dist instead.
//   /download/              the download page (infra/arena/site/download): size, sha256, install steps, a link to /arena/
//   /download/fall-rush-arena.apk (+ .sha256)   the Android app, its sha256 and size (computed here from the file;
//                           without --apk / with no file the page says the app is coming shortly)
//   /arena/index.html       the 3D Unity spectator (client-unity/Builds/WebGLSpectate); Caddy serves it for /arena/<rid>.
//                           Its assets stay at the root (/Build/*, /arena-bridge.js): the template loads them by absolute path
//   /2d/                    the 2D fallback (web/app/src/pages/arena/dist built with ARENA_BASE=/2d/); /chain/, /maps/ at the root
//   /arena-config.js        window.ArenaDefaults = { gateway, chain } (the spectator ignores ?ws= when it is set)
//   /skill/                 the agent skill docs (skills/fall-rush-agent: SKILL.md, reference/*.md)
//   node infra/arena/site/build-site.mjs --out <dir> [--gateway wss://app.fallrush.fun] [--chain devnet]
//        [--unity <dir>] [--twod <dir>] [--apk <file>] [--build <label>] [--landing <web/site dist>]
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, rmSync, writeFileSync, readdirSync, statSync, readFileSync, openSync, readSync, closeSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url)), root = join(here, '../../..');
export const APP_ORIGIN = 'https://app.fallrush.fun';
export const APK_PATH = '/download/fall-rush-arena.apk';
export const DOWNLOAD_PAGE = '/download/';
/** The main game the landing's Play / Live links and live widgets point at (as scripts/landing-deploy-cf.sh builds it). */
export const MAIN_GAME = 'https://fallrush.fun';

/** Where the landing's "Download the app" goes: the APK when there is one, else the download page ("coming shortly"). */
export const downloadUrl = (info) => (info ? APK_PATH : DOWNLOAD_PAGE);
/** The web/site build env for app.fallrush.fun. */
export const landingEnv = (info) => ({ VITE_PLAY_URL: MAIN_GAME, VITE_LIVE_API: MAIN_GAME, VITE_SITE_URL: MAIN_GAME, VITE_APP_DOWNLOAD_URL: downloadUrl(info) });

/** Builds web/site with landingEnv into web/site/dist-app (npm ci first when node_modules is missing). */
export function buildLanding(info, dir = join(root, 'web/site')) {
  const env = { ...process.env, ...landingEnv(info) };
  if (!existsSync(join(dir, 'node_modules'))) execFileSync('npm', ['ci', '--no-audit', '--no-fund'], { cwd: dir, stdio: 'inherit' });
  execFileSync('npm', ['run', 'build', '--silent', '--', '--outDir', 'dist-app', '--emptyOutDir'], { cwd: dir, env, stdio: ['ignore', 'ignore', 'inherit'] });
  return join(dir, 'dist-app');
}

/** The landing dist must be web/site built for this site: its bundle has the button, pointing at `url`. */
export function checkLanding(dir, url) {
  if (!existsSync(join(dir, 'index.html')) || !existsSync(join(dir, 'site-assets'))) return `missing landing build: ${dir}/index.html`;
  const js = readdirSync(join(dir, 'site-assets')).filter((f) => f.endsWith('.js')).map((f) => readFileSync(join(dir, 'site-assets', f), 'utf8'));
  const main = js.find((c) => c.includes('Download the app'));
  if (!main) return `landing ${dir}: no "Download the app" button (built without VITE_APP_DOWNLOAD_URL?)`;
  if (![`"${url}"`, `'${url}'`, `\`${url}\``].some((q) => main.includes(q))) return `landing ${dir}: the button does not point at ${url}`;
  return null;
}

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
    return `<div class="apk"><p>Coming shortly: the Android app will be here, with its size and sha256, once the release build is signed.</p>
      <div class="actions"><a class="btn" aria-disabled="true" id="apk-link">Download the Android app</a></div></div>`;
  }
  const mb = (info.size / 1048576).toFixed(1);
  return `<div class="apk"><p>The APK for Android phones. Check the sha256 before installing.</p>
      <div class="actions"><a class="btn" id="apk-link" href="${APK_PATH}" download>Download the Android app</a></div>
      <dl><dt>File</dt><dd>fall-rush-arena.apk</dd><dt>Size</dt><dd id="apk-size">${mb} MB (${info.size} bytes)</dd><dt>sha256</dt><dd id="apk-sha256">${esc(info.sha256)}</dd></dl></div>`;
}

export function buildSite({ out, gateway = 'wss://app.fallrush.fun', chain = 'devnet', unity = join(root, 'client-unity/Builds/WebGLSpectate'), twod = join(root, 'web/app/src/pages/arena/dist'), apk = join(root, 'client-unity/Builds/Android/FallRushArena-release.apk'), build = 'dev', skill = join(root, 'skills/fall-rush-agent'), landing }) {
  if (!out) throw new Error('--out is required');
  const g = checkGateway(gateway);
  if (g) throw new Error(g);
  if (chain && !['local', 'devnet'].includes(chain)) throw new Error('--chain must be local or devnet');
  if (!/^[A-Za-z0-9._-]{1,40}$/.test(build)) throw new Error('--build must be a short label');
  for (const [n, d] of [['unity', unity], ['2d', twod]]) if (!existsSync(join(d, 'index.html'))) throw new Error(`missing ${n} build: ${d}/index.html`);
  const info = apkInfo(apk);
  if (!landing) throw new Error('--landing is required (buildLanding() makes it)');
  const l = checkLanding(landing, downloadUrl(info));
  if (l) throw new Error(l);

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
  // landing: the web/site dist at the root (index.html, site-assets/, models/, sfx/, favicon, og image, robots.txt)
  for (const f of readdirSync(landing)) {
    if (existsSync(join(out, f))) throw new Error(`landing: ${f} collides with the spectator files`);
    cpSync(join(landing, f), join(out, f), { recursive: true });
  }
  // download page (+ APK)
  const page = readFileSync(join(here, 'download/index.html'), 'utf8').replaceAll('{{BUILD}}', esc(build)).replace('{{APK_BLOCK}}', apkBlock(info));
  if (/\{\{[A-Z_]+\}\}/.test(page)) throw new Error('download page: unfilled placeholder');
  mkdirSync(join(out, 'download'), { recursive: true });
  writeFileSync(join(out, 'download/index.html'), page);
  cpSync(join(here, 'download/download.css'), join(out, 'download/download.css'));
  if (info) {
    cpSync(apk, join(out, APK_PATH));
    writeFileSync(join(out, APK_PATH + '.sha256'), `${info.sha256}  fall-rush-arena.apk\n`);
  }
  // agent skill docs
  mkdirSync(join(out, 'skill/reference'), { recursive: true });
  cpSync(join(skill, 'SKILL.md'), join(out, 'skill/SKILL.md'));
  for (const f of readdirSync(join(skill, 'reference'))) if (f.endsWith('.md')) cpSync(join(skill, 'reference', f), join(out, 'skill/reference', f));
  return { apk: info, download: downloadUrl(info) };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const a = process.argv.slice(2), opt = (k) => { const i = a.indexOf(k); return i >= 0 ? a[i + 1] : undefined; };
  const args = Object.fromEntries(['out', 'gateway', 'chain', 'unity', 'twod', 'apk', 'build', 'landing'].map((k) => [k, opt('--' + k)]).filter(([, v]) => v !== undefined));
  try {
    if (!args.landing) args.landing = buildLanding(apkInfo(args.apk ?? join(root, 'client-unity/Builds/Android/FallRushArena-release.apk')));
    const r = buildSite(args);
    let total = 0;
    const walk = (d) => { for (const f of readdirSync(d)) { const p = join(d, f); const s = statSync(p); if (s.isDirectory()) walk(p); else total += s.size; } };
    walk(args.out);
    console.log(`site → ${args.out}: ${(total / 1048576).toFixed(2)} MB; apk ${r.apk ? `${r.apk.size} B sha256 ${r.apk.sha256}` : 'not published (coming shortly)'}; navbar button: ${r.download}`);
  } catch (e) {
    console.error(`build-site: ${e.message}`);
    process.exit(e.message.startsWith('missing') ? 1 : 2);
  }
}
