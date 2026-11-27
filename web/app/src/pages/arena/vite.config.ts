// The Arena spectator's own build (hosted on its own domain, separate from the web app):
//   cd web/app && npx vite build --config src/pages/arena/vite.config.ts
//   cd web/app && npx vite --config src/pages/arena/vite.config.ts     (dev; ?ws=ws://127.0.0.1:8797&world=x)
// publicDir = web/app/public (read-only here: /chain/rush_core.wasm and /maps/* from `node scripts/assets.mjs`).
import { defineConfig } from 'vite';
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const pub = join(here, '../../../public');

// the same ?v= cache-buster as the web app (a hash of public/chain), so a wasm fix reaches viewers at once
function chainVersion(): string {
  const dir = join(pub, 'chain');
  if (!existsSync(dir)) return 'dev';
  const h = createHash('sha256');
  for (const f of readdirSync(dir).filter((f) => /\.(js|json|wasm)$/.test(f)).sort()) { h.update(f); h.update(readFileSync(join(dir, f))); }
  return h.digest('hex').slice(0, 12);
}

// ship only what this page loads: rush_core.wasm + the map blobs / board art (not the web app's chain bundle,
// configs or other public files: no wallet code on this domain)
const SHIP = ['chain/rush_core.wasm', ...['BlockPartyDash', 'GooTower', 'StarScramble', 'CrumbleShelf', 'Lobby'].flatMap((m) => [`maps/${m}.mapblob`, `maps/${m}.board.json`])];
const shipPublic = () => ({
  name: 'arena-ship-public',
  apply: 'build' as const,
  closeBundle() {
    for (const f of SHIP) {
      const src = join(pub, f);
      if (!existsSync(src)) { if (!f.endsWith('CrumbleShelf.board.json') && !f.endsWith('Lobby.board.json')) console.warn(`arena: missing ${src} (run node scripts/assets.mjs)`); continue; }
      mkdirSync(dirname(join(here, 'dist', f)), { recursive: true });
      cpSync(src, join(here, 'dist', f));
    }
  },
});

export default defineConfig({
  plugins: [shipPublic()],
  root: here,
  publicDir: pub,
  base: process.env.ARENA_BASE || '/', // the hosted site serves this page at /2d/ (ARENA_BASE=/2d/); / is the 3D page
  build: { target: 'es2020', outDir: join(here, 'dist'), emptyOutDir: true, assetsInlineLimit: 0, copyPublicDir: false },
  define: { __CHAIN_V__: JSON.stringify(chainVersion()) },
  server: { port: 5178, strictPort: false },
});
