// Entry point for `node --test skills/fall-rush-agent/test/` (Node resolves the directory through package.json
// `main`): imports every *.test.mjs next to it, so each one's tests run. `node --test test/*.test.mjs` works too.
import { readdirSync } from 'node:fs';
import { dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
for (const f of readdirSync(here).filter((n) => n.endsWith('.test.mjs')).sort()) await import(pathToFileURL(`${here}/${f}`).href);
