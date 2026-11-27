// rc_hazards on the WASM build vs the golden file the FFI test checks (crates/rush-core-ffi/tests/hazards.rs):
//   node crates/rush-core-ffi/tests/hazards-wasm.mjs <rush_core_wasm.wasm> <repo root>
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
const [wasmPath, root] = process.argv.slice(2);
const { instance } = await WebAssembly.instantiate(readFileSync(wasmPath), {});
const x = instance.exports;
const mem = () => new Uint8Array(x.memory.buffer);
const put = (bytes) => { const p = x.rc_alloc(bytes.length); mem().set(bytes, p); return p; };
const fnv = (h, b) => { for (const v of b) { h ^= BigInt(v); h = BigInt.asUintN(64, h * 0x100000001b3n); } return h; };
const TICKS = 900, EVERY = 45, CAP = 24 * 512;
let text = '# rc_hazards v1: map seed records fnv64 (crates/rush-core-ffi/tests/hazards.rs)\n';
for (const f of readdirSync(join(root, 'maps')).filter((n) => n.endsWith('.mapblob')).sort()) {
  const map = readFileSync(join(root, 'maps', f));
  for (let seed = 1n; seed <= 3n; seed++) {
    const cfg = new Uint8Array(24); const cv = new DataView(cfg.buffer);
    cv.setUint32(0, 30, true); cv.setUint32(4, 0xfff, true); cv.setUint32(8, 0xfff, true); cv.setBigUint64(16, seed, true);
    const mp = put(map), cp = put(cfg);
    const h = x.rc_init(mp, map.length, cp);
    const out = x.rc_alloc(CAP);
    let d = 0xcbf29ce484222325n, recs = 0;
    for (let t = 0; t <= TICKS; t++) {
      if (t % EVERY === 0) {
        const n = x.rc_hazards(h, out, CAP) >>> 0;
        const nb = new Uint8Array(4); new DataView(nb.buffer).setUint32(0, n, true);
        d = fnv(d, nb);
        d = fnv(d, mem().slice(out, out + n * 24));
        recs += n;
      }
      x.rc_step(h, 0);
    }
    x.rc_free(h); x.rc_dealloc(out, CAP); x.rc_dealloc(mp, map.length); x.rc_dealloc(cp, 24);
    text += `${f.replace('.mapblob', '')} ${seed} ${recs} ${d.toString(16).padStart(16, '0')}\n`;
  }
}
const want = readFileSync(join(root, 'crates/rush-core-ffi/tests/hazards_v1.txt'), 'utf8');
const ok = text === want;
console.log(ok ? `rc_hazards wasm = ffi golden (${text.split('\n').length - 2} cases) OK` : `MISMATCH\n${text}`);
process.exit(ok ? 0 : 1);
