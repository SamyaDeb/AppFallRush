// FIN-07: builds the app.fallrush.fun site into a temp dir from stand-in 3D / 2D / landing builds and checks the files,
// the landing (web/site at /), the download page (approved claims, APK sha256 + size, install steps, links), the
// Caddyfile and nginx lines; with web/site/node_modules present, also the real web/site build with and without the button.
//   node --test infra/arena/site/build-site.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildSite, checkGateway, apkInfo, checkLanding, landingEnv, APK_PATH } from './build-site.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const CLAIM = "All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat; agents' strategies are committed and revealed on-chain before each beat runs.";

function fixture() {
  const t = mkdtempSync(join(tmpdir(), 'arena-site-'));
  const unity = join(t, 'unity'), twod = join(t, '2d-dist');
  mkdirSync(join(unity, 'Build'), { recursive: true });
  mkdirSync(join(unity, 'StreamingAssets'), { recursive: true });
  writeFileSync(join(unity, 'index.html'), '<!DOCTYPE html><title>Arena Spectator (3D)</title><script src="/arena-config.js"></script>');
  writeFileSync(join(unity, 'arena-bridge.js'), '// bridge');
  writeFileSync(join(unity, 'Build/abc123.loader.js'), '// loader');
  writeFileSync(join(unity, 'StreamingAssets/secret-ish.txt'), 'not shipped');
  for (const d of ['assets', 'chain', 'maps']) mkdirSync(join(twod, d), { recursive: true });
  writeFileSync(join(twod, 'index.html'), '<!DOCTYPE html><title>Arena 2D</title>');
  writeFileSync(join(twod, 'assets/x.js'), '// 2d');
  writeFileSync(join(twod, 'chain/rush_core.wasm'), 'wasm');
  writeFileSync(join(twod, 'maps/m.png'), 'png');
  const landing = (url) => {
    const d = join(t, 'landing-' + (url ? 'apk' : 'page'));
    for (const x of ['site-assets', 'models', 'sfx']) mkdirSync(join(d, x), { recursive: true });
    writeFileSync(join(d, 'index.html'), '<!doctype html><title>Fall Rush — the knockout party game that runs on Solana</title><div id="root"></div>');
    writeFileSync(join(d, 'site-assets/index-abc.js'), `const U="${url ? APK_PATH : '/download/'}";jsx("a",{href:U,children:"Download the app"});const P="https://fallrush.fun/play";`);
    writeFileSync(join(d, 'favicon.png'), 'png');
    return d;
  };
  const apk = join(t, 'app.apk');
  writeFileSync(apk, Buffer.concat([Buffer.from('PK\x03\x04', 'binary'), Buffer.alloc(2048, 7)]));
  return { t, unity, twod, apk, out: join(t, 'site'), withApk: landing(true), noApk: landing(false) };
}

test('the site has the main landing at /, the download page + APK with its sha256, the 3D at /arena/, the 2D at /2d/, the skill docs', () => {
  const f = fixture();
  try {
    const r = buildSite({ out: f.out, unity: f.unity, twod: f.twod, apk: f.apk, build: 'abc1234', landing: f.withApk });
    assert.equal(r.download, APK_PATH);
    const sha = createHash('sha256').update(readFileSync(f.apk)).digest('hex');
    assert.equal(r.apk.sha256, sha);
    for (const p of ['index.html', 'site-assets/index-abc.js', 'favicon.png', 'download/index.html', 'download/download.css', 'arena/index.html', 'Build/abc123.loader.js', 'arena-bridge.js',
      'arena-config.js', '2d/index.html', '2d/assets/x.js', 'chain/rush_core.wasm', 'maps/m.png', 'download/fall-rush-arena.apk',
      'download/fall-rush-arena.apk.sha256', 'skill/SKILL.md', 'skill/reference/api.md', 'skill/reference/rules.md']) {
      assert.ok(existsSync(join(f.out, p)), p);
    }
    assert.ok(!existsSync(join(f.out, 'StreamingAssets')), 'StreamingAssets is not shipped');
    assert.match(readFileSync(join(f.out, 'arena/index.html'), 'utf8'), /Arena Spectator \(3D\)/, '/arena/ is the 3D page');
    assert.deepEqual(readFileSync(join(f.out, APK_PATH)), readFileSync(f.apk));
    assert.equal(readFileSync(join(f.out, 'download/fall-rush-arena.apk.sha256'), 'utf8'), `${sha}  fall-rush-arena.apk\n`);
    assert.equal(readFileSync(join(f.out, 'arena-config.js'), 'utf8'), 'window.ArenaDefaults = {"gateway":"wss://app.fallrush.fun","chain":"devnet"};\n');

    assert.match(readFileSync(join(f.out, 'index.html'), 'utf8'), /Fall Rush — the knockout party game/, '/ is the main landing');
    assert.ok(!existsSync(join(f.out, 'landing.js')), 'the old Arena landing is gone');
    const page = readFileSync(join(f.out, 'download/index.html'), 'utf8');
    assert.ok(page.replace(/\s+/g, ' ').includes(CLAIM), 'approved claim, verbatim');
    assert.match(page, /Devnet test chips, no real money\./);
    assert.match(page, /Fall Rush Arena runs on its own program, separate from the live Fall Rush game\./);
    assert.match(page, /href="\/download\/fall-rush-arena\.apk" download>Download the Android app</);
    assert.ok(page.includes(`<dd id="apk-sha256">${sha}</dd>`));
    assert.ok(page.includes('(2052 bytes)'));
    assert.match(page, /allow installs from unknown sources/);
    assert.match(page, /<a class="quiet" id="arena-link" href="\/arena\/">Arena<\/a>/, 'a small Arena link back to /arena/');
    for (const href of ['/', '/arena/', '/skill/SKILL.md', '/download/download.css?v=abc1234']) assert.ok(page.includes(`href="${href}"`), href);
    assert.doesNotMatch(page, /\{\{|fully on-?chain|trustless|cheat-?proof|provably fair/i);
    assert.doesNotMatch(page, /<script>(?!<\/script>)/, 'no inline script (the landing CSP is script-src self)');
    // every fallrush.fun host the page names is app.fallrush.fun (it names none: same-origin links only)
    assert.doesNotMatch(page, /https?:\/\//);
  } finally { rmSync(f.t, { recursive: true, force: true }); }
});

test('without an APK the navbar button goes to /download/, which says coming shortly; no APK file', () => {
  const f = fixture();
  try {
    const r = buildSite({ out: f.out, unity: f.unity, twod: f.twod, apk: join(f.t, 'missing.apk'), landing: f.noApk });
    assert.equal(r.apk, null);
    assert.equal(r.download, '/download/');
    assert.ok(!existsSync(join(f.out, APK_PATH)));
    const page = readFileSync(join(f.out, 'download/index.html'), 'utf8');
    assert.match(page, /Coming shortly/);
    assert.match(page, /aria-disabled="true" id="apk-link">Download the Android app/);
    assert.doesNotMatch(page, /apk-sha256/);
  } finally { rmSync(f.t, { recursive: true, force: true }); }
});

test('refusals: other fallrush.fun gateways, cleartext off loopback, a non-zip APK, a missing build', () => {
  assert.equal(checkGateway('wss://app.fallrush.fun'), null);
  assert.equal(checkGateway('ws://127.0.0.1:8790'), null);
  for (const g of ['wss://fallrush.fun', 'wss://www.fallrush.fun', 'wss://x.app.fallrush.fun', 'ws://app.fallrush.fun', 'wss://app.fallrush.fun/v1',
    'ws://gw.example', 'wss://u@app.fallrush.fun', 'https://app.fallrush.fun']) assert.ok(checkGateway(g), g);
  const f = fixture();
  try {
    writeFileSync(f.apk, 'not a zip');
    assert.throws(() => apkInfo(f.apk), /not an APK/);
    assert.throws(() => buildSite({ out: f.out, unity: join(f.t, 'none'), twod: f.twod, apk: null, landing: f.noApk }), /missing unity build/);
    assert.throws(() => buildSite({ out: f.out, unity: f.unity, twod: f.twod, apk: null, gateway: 'wss://www.fallrush.fun', landing: f.noApk }), /FIN-07/);
    // the landing must be the build with the button, pointing where the APK is (or is not)
    assert.throws(() => buildSite({ out: f.out, unity: f.unity, twod: f.twod, apk: null }), /--landing is required/);
    assert.throws(() => buildSite({ out: f.out, unity: f.unity, twod: f.twod, apk: null, landing: f.withApk }), /does not point at \/download\//);
    writeFileSync(join(f.noApk, 'site-assets/index-abc.js'), 'jsx("a",{children:"Play the beta"})');
    assert.match(checkLanding(f.noApk, '/download/'), /no "Download the app" button/);
    writeFileSync(join(f.noApk, 'arena-config.js'), '// clash');
    writeFileSync(join(f.noApk, 'site-assets/index-abc.js'), 'const U="/download/";"Download the app"');
    assert.throws(() => buildSite({ out: f.out, unity: f.unity, twod: f.twod, apk: null, landing: f.noApk }), /collides/);
  } finally { rmSync(f.t, { recursive: true, force: true }); }
});

test('Caddyfile: app.fallrush.fun only, gateway / relay proxies, internal blocked, spectator CSP header, APK type, gzip, HSTS', () => {
  const c = readFileSync(join(HERE, '..', 'Caddyfile'), 'utf8');
  const code = c.split('\n').filter((l) => !/^\s*#/.test(l)).join('\n');
  const sites = [...code.matchAll(/^(\S[^{\n]*)\{\s*$/gm)].map((m) => m[1].trim());
  assert.deepEqual(sites, ['app.fallrush.fun'], 'one site block, exactly app.fallrush.fun');
  assert.doesNotMatch(code.replace(/(?<![\w.-])app\.fallrush\.fun(?![\w-]|\.\w)/g, ''), /fallrush\.fun/, 'no other fallrush.fun host');
  const has = (re, what) => assert.match(code, re, what);
  has(/^\tencode gzip$/m, 'gzip');
  has(/Strict-Transport-Security "max-age=31536000"/, 'HSTS');
  assert.doesNotMatch(code, /includeSubDomains|preload/, 'HSTS covers this host only');
  has(/@internal path \/internal \/internal\/\* \/metrics \/metrics\/\*\n\thandle @internal \{\n\t\trespond 404/, '/internal, /metrics blocked');
  has(/@gateway path \/v1\/\* \/replay\/\* \/healthz\n\thandle @gateway \{\n\t\treverse_proxy 127\.0\.0\.1:8790 \{/, '/v1/* → gateway');
  has(/handle \/relay \{\n\t\treverse_proxy 127\.0\.0\.1:8788\n/, '/relay → relay (WebSocket upgrades pass through)');
  assert.doesNotMatch(code, /8791/, 'the bridge is never proxied');
  has(/@spectator path \/arena \/arena\/\* \/2d \/2d\/\* \/Build\/\*/, 'spectator paths');
  has(/header @spectator \{\n\t\tContent-Security-Policy "frame-ancestors https:\/\/app\.bytearena\.fun https:\/\/bytearena\.fun; connect-src 'self' blob: data: wss:\/\/app\.fallrush\.fun"/, 'CSP header on the spectator');
  assert.doesNotMatch(code, /<meta/);
  has(/frame-ancestors 'none'/, 'the landing is not framed');
  has(/@apk path \/download\/fall-rush-arena\.apk\n\theader @apk \{\n\t\tContent-Type "application\/vnd\.android\.package-archive"/, 'APK media type');
  has(/root \* \/srv\/arena-app/);
  has(/handle \/arena\/\* \{\n\t\ttry_files \{path\} \/arena\/index\.html/, '/arena/<rid> → the 3D page');
  has(/handle \/2d\/\* \{\n\t\ttry_files \{path\} \{path\}\/ \/2d\/index\.html/, '/2d/ fallback');
});

test('nginx: the landing documents get their own CSP (fonts, wasm, blob textures) and the SPA routes; the rest stays strict', () => {
  const c = readFileSync(join(HERE, '..', 'vps/nginx-arena-app.conf'), 'utf8');
  assert.match(c, /location = \/ \{\n\s+try_files \/index\.html =404;/);
  assert.match(c, /location ~ \^\/\(index\\\.html\|join\|privacy\)\/\?\$ \{\n\s+try_files \/index\.html =404;/);
  const csp = [...c.matchAll(/add_header Content-Security-Policy "([^"]+)"/g)].map((m) => m[1]);
  const landing = csp.filter((p) => p.includes('fonts.googleapis.com'));
  assert.equal(landing.length, 2, 'the landing CSP on / and /join|/privacy only');
  assert.match(c, /location \^~ \/api\/ \{[^}]*return 403 '\{"error":"forbidden"\}';/, '/api/: JSON, the join form shows its own message');
  assert.match(c, /# >>> arena landing[\s\S]*# <<< arena landing\n\n    location \/ \{/, 'the marked block, before location /');
  for (const p of landing) {
    assert.match(p, /script-src 'self' 'wasm-unsafe-eval' 'unsafe-hashes' 'sha256-[A-Za-z0-9+\/=]+' https:\/\/challenges\.cloudflare\.com;/);
    assert.match(p, /font-src 'self' https:\/\/fonts\.gstatic\.com/);
    assert.match(p, /connect-src 'self' blob: data:;/, 'the landing connects only to its own origin (3707776)');
    assert.match(p, /frame-ancestors 'none'/);
    assert.doesNotMatch(p, /script-src[^;]*'unsafe-inline'/);
  }
  assert.ok(csp.includes("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"), 'the strict server default stays');
});

const SITE = join(HERE, '../../../web/site');
test('web/site: unset VITE_APP_DOWNLOAD_URL builds no button; set, the bundle has it with the URL', { skip: !existsSync(join(SITE, 'node_modules')) && 'web/site/node_modules missing' }, () => {
  const t = mkdtempSync(join(tmpdir(), 'arena-landing-'));
  const build = (env, outDir) => execFileSync('npx', ['vite', 'build', '--outDir', outDir, '--emptyOutDir', '--logLevel', 'silent'], { cwd: SITE, env: { ...process.env, ...env } });
  try {
    const live = { VITE_PLAY_URL: 'https://fallrush.fun', VITE_LIVE_API: 'https://fallrush.fun', VITE_SITE_URL: 'https://fallrush.fun' };
    build(live, join(t, 'live'));
    assert.match(checkLanding(join(t, 'live'), '/download/'), /no "Download the app" button/);
    build(landingEnv(null), join(t, 'app'));
    assert.equal(checkLanding(join(t, 'app'), '/download/'), null);
    build(landingEnv({}), join(t, 'apk'));
    assert.equal(checkLanding(join(t, 'apk'), APK_PATH), null);
  } finally { rmSync(t, { recursive: true, force: true }); }
});
