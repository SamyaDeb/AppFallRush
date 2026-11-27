import { startEmulated } from "../src/app.ts";
import { Client, TOKEN, tmp, playBeat } from "./helpers.ts";
const st = await startEmulated({ dataDir: tmp(), token: TOKEN, quiet: process.env.Q !== "0", walSync: false });
const c = new Client(st.url);
const t0 = Date.now();
const r = await c.create({ agent_mask: 0xfff, window_ms: 10_000 });
console.log("create", r.status, r.body, Date.now() - t0, "ms");
let w = (await c.world(r.body.match)).body;
console.log("world", w.beat, w.gate_reached, w.elig_mask, w.world_b64.length);
for (let b = 0; b < 30 && !(w.phase >= 11); b++) { w = await playBeat(c, r.body.arena, r.body.match, b, w.elig_mask); console.log("beat", b, "gate tick", w.gate_tick, "phase", w.phase, Date.now() - t0, "ms"); }
await new Promise((x) => setTimeout(x, 2000));
console.log(st.bridge.summary(st.bridge.matches.get(r.body.match)!), st.bridge.matches.get(r.body.match)!.state);
console.log("events", st.pusher.sent.map((e) => e.kind).reduce((m: any, k: any) => ((m[k] = (m[k] ?? 0) + 1), m), {}));
await st.stop();
