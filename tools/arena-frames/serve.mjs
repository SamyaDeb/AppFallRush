#!/usr/bin/env node
// Replays a recorded frame stream (record.mjs JSONL) as a fake gateway /v1/watch/{id} WebSocket, at real speed.
//
//   node tools/arena-frames/serve.mjs <rec.jsonl> [--port 8797] [--speed 1] [--loop]
//        [--drop-at-s 20]     close every client's socket once, N seconds into its playback (tests reconnect + resume)
//        [--slow]             slow network: deliver in irregular clumps (0.3–2.5 s) instead of message by message
//        [--reload-at-beat 9] after that beat's last frame, send a `reload` (P0 path) built from the snapshot's World
//
// Like the gateway (http.rs `spectate`): on connect a `snapshot`, then the recorded messages from beat
// `from_beat - 0` (query `?from_beat=b`, default: from the start of the file); a client `{"t":"resume","beat":b}`
// re-sends a snapshot and the messages of beats ≥ b already played, then continues live. Any world id is accepted.
// Also serves GET /healthz. No dependencies (a minimal RFC 6455 server: text frames, close, ping/pong).
import { createServer } from 'node:http';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';

const args = process.argv.slice(2);
const flag = (k) => args.includes(k);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d; };
const file = args.find((a, i) => !a.startsWith('--') && !(i > 0 && args[i - 1].startsWith('--') && !['--loop', '--slow'].includes(args[i - 1])));
if (!file) { console.error('usage: serve.mjs <rec.jsonl> [--port 8797] [--speed 1] [--loop] [--drop-at-s N] [--slow] [--reload-at-beat B]'); process.exit(2); }
const port = Number(opt('--port', 8797)), speed = Number(opt('--speed', 1));
const dropAt = opt('--drop-at-s', null), reloadAt = opt('--reload-at-beat', null);
const lines = readFileSync(file, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
const snap = lines.find((l) => l.m.t === 'snapshot')?.m;
if (!snap) { console.error('serve: the file has no snapshot'); process.exit(1); }
let recs = lines.filter((l) => l.m.t !== 'snapshot');
if (reloadAt != null) recs = injectReload(recs, Number(reloadAt));

/** The beat a message belongs to (for resume): its own `beat`, else the beat of the last frame before it. */
let cur = snap.beat ?? 0;
for (const r of recs) { if (typeof r.m.beat === 'number' && r.m.t !== 'chain') cur = r.m.beat; r.beat = typeof r.m.beat === 'number' ? r.m.beat : cur; }

function injectReload(rs, beat) {
  let last = -1;
  rs.forEach((r, i) => { if (r.m.t === 'frame' && r.m.beat === beat) last = i; });
  if (last < 0) { console.error(`serve: no frames for beat ${beat}`); return rs; }
  const f = rs[last].m;
  const rl = { at: rs[last].at + 1, m: { t: 'reload', beat, tick: f.tick, hash: 'synthetic', world_bytes: snap.world_bytes, synthetic: true } };
  return [...rs.slice(0, last + 1), rl, ...rs.slice(last + 1)];
}

// map_key → the snapshot's round fields (view.rs `snapshot` / frames.rs ROUND_NAMES, mode_name)
const ROUND_OF = { 0: [1, 'Capsule Run (Race)', 'race'], 1: [2, 'Goo Tower (Survival)', 'survival'], 2: [3, 'Star Fountain (Skill)', 'skill'], 3: [4, 'Lid Flip (Final)', 'final'], 254: [0, 'Lobby', 'none'] };
function snapshotFor(sent) {
  // the state at the replay point, like a real gateway's current snapshot: tick / beat of the last frame sent and the
  // map of the last round_start sent (the gateway's snapshot names the map already loaded, even while the ring still
  // holds the previous round's frames). world_bytes stays the file's first snapshot (the recording has no other).
  const lastF = [...sent].reverse().find((r) => r.m.t === 'frame');
  const rs = [...sent].reverse().find((r) => r.m.t === 'event' && r.m.kind === 'round_start');
  const out = { ...snap, tick: lastF ? lastF.m.tick : snap.tick, beat: lastF ? lastF.m.beat : snap.beat };
  if (rs && rs.m.map_key !== snap.map_key && ROUND_OF[rs.m.map_key]) {
    const [round, round_name, mode] = ROUND_OF[rs.m.map_key];
    Object.assign(out, { map_key: rs.m.map_key, round, round_name, mode, world_bytes_stale: true });
  }
  return out;
}

// ---- minimal WebSocket server
const enc = (text) => {
  const p = Buffer.from(text, 'utf8');
  const h = p.length < 126 ? Buffer.from([0x81, p.length]) : p.length < 65536 ? Buffer.from([0x81, 126, p.length >> 8, p.length & 255]) : (() => { const b = Buffer.alloc(10); b[0] = 0x81; b[1] = 127; b.writeBigUInt64BE(BigInt(p.length), 2); return b; })();
  return Buffer.concat([h, p]);
};
function parseFrames(buf, onMsg) {
  let o = 0;
  while (buf.length - o >= 2) {
    const op = buf[o] & 15, masked = buf[o + 1] & 128;
    let len = buf[o + 1] & 127, p = o + 2;
    if (len === 126) { if (buf.length < p + 2) break; len = buf.readUInt16BE(p); p += 2; }
    else if (len === 127) { if (buf.length < p + 8) break; len = Number(buf.readBigUInt64BE(p)); p += 8; }
    const mk = masked ? buf.subarray(p, p + 4) : null; if (masked) p += 4;
    if (buf.length < p + len) break;
    const data = Buffer.from(buf.subarray(p, p + len));
    if (mk) for (let i = 0; i < data.length; i++) data[i] ^= mk[i & 3];
    onMsg(op, data);
    o = p + len;
  }
  return buf.subarray(o);
}

const srv = createServer((req, res) => {
  if (req.url.startsWith('/healthz')) { res.writeHead(200, { 'content-type': 'application/json' }); res.end('{"ok":true,"replay":true}'); return; }
  res.writeHead(404); res.end('not found');
});
srv.on('upgrade', (req, sock) => {
  const u = new URL(req.url, 'http://x');
  if (!/^\/v1\/watch\/[^/]+$/.test(u.pathname)) { sock.end('HTTP/1.1 404 Not Found\r\n\r\n'); return; }
  const key = req.headers['sec-websocket-key'];
  const acc = createHash('sha1').update(key + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
  sock.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${acc}\r\n\r\n`);
  sock.setNoDelay(true);
  const fromBeat = u.searchParams.has('from_beat') ? Number(u.searchParams.get('from_beat')) : null;
  client(sock, fromBeat);
});

let clients = 0;
function client(sock, fromBeat) {
  const id = ++clients;
  let open = true, i = 0, timer = null, dropped = false, rest = Buffer.alloc(0);
  const sent = [];
  const send = (m) => { if (open) sock.write(enc(JSON.stringify(m))); };
  const t0 = Date.now();
  // a resuming client (from_beat) gets the played history of those beats at once; a new one starts at the top
  const start = (b) => {
    send(snapshotFor(sent));
    if (b != null) for (const r of sent) if (r.beat >= b) send(r.m);
  };
  if (fromBeat != null) {
    // a fresh connection with from_beat: fast-forward the file to the shared "live" point (wall clock since start)
    const live = (Date.now() - started) * speed;
    while (i < recs.length && recs[i].at <= live) sent.push(recs[i++]);
    start(fromBeat);
  } else start(null);
  const base = i < recs.length ? recs[i].at : 0, tBase = Date.now();
  const tick = () => {
    if (!open) return;
    const now = (Date.now() - tBase) * speed + base;
    let batch = 0;
    while (i < recs.length && recs[i].at <= now) { send(recs[i].m); sent.push(recs[i]); i++; batch++; }
    if (i >= recs.length) {
      if (flag('--loop')) { i = 0; sent.length = 0; send(snap); }
      else { timer = null; return; }
    }
    if (dropAt != null && !dropped && Date.now() - t0 > Number(dropAt) * 1000) {
      dropped = true; console.error(`serve: client ${id} dropped at ${dropAt}s (i=${i})`); sock.destroy(); open = false; return;
    }
    const wait = flag('--slow') ? 300 + Math.random() * 2200 : Math.max(5, Math.min(50, (recs[i]?.at ?? now) - now) / speed);
    timer = setTimeout(tick, wait);
  };
  tick();
  sock.on('data', (d) => {
    rest = parseFrames(Buffer.concat([rest, d]), (op, data) => {
      if (op === 8) { open = false; sock.end(); return; }
      if (op === 9) { sock.write(Buffer.concat([Buffer.from([0x8a, data.length]), data])); return; }
      if (op === 1) { try { const m = JSON.parse(data.toString('utf8')); if (m.t === 'resume' && typeof m.beat === 'number') start(m.beat); } catch {} }
    });
  });
  sock.on('close', () => { open = false; if (timer) clearTimeout(timer); });
  sock.on('error', () => { open = false; });
}
const started = Date.now();
srv.listen(port, '127.0.0.1', () => console.error(`serve: ${recs.length + 1} messages from ${file} on ws://127.0.0.1:${port}/v1/watch/<any> (speed ${speed}${flag('--slow') ? ', slow' : ''}${dropAt ? `, drop at ${dropAt}s` : ''}${reloadAt ? `, reload after beat ${reloadAt}` : ''})`));
