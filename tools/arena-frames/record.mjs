#!/usr/bin/env node
// Records a spectator frame stream (/v1/watch/{world}) as JSONL: one line per message,
// {"at": <ms since the first message>, "m": <the message as received>}.
//
//   node tools/arena-frames/record.mjs <ws-url> <out.jsonl> [--idle-s 30] [--max-s 3600]
//
// Stops when the socket closes, after `--idle-s` seconds with no message, after `--max-s`, or 8 s after the
// match ended (a `chain` settle / abort, or an `event` champion). Node ≥ 22 (global WebSocket). Read-only: it never
// sends anything (the stream ignores client messages except `resume`).
import { createWriteStream } from 'node:fs';

const args = process.argv.slice(2);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? Number(args[i + 1]) : d; };
const [url, out] = args.filter((a, i) => !a.startsWith('--') && !(i > 0 && args[i - 1].startsWith('--')));
if (!url || !out) { console.error('usage: record.mjs <ws-url> <out.jsonl> [--idle-s 30] [--max-s 3600]'); process.exit(2); }
const idleS = opt('--idle-s', 30), maxS = opt('--max-s', 3600);

const file = createWriteStream(out);
let t0 = 0, n = 0, last = Date.now(), endAt = 0;
const counts = {};
const ws = new WebSocket(url);
const finish = (why) => {
  clearInterval(timer);
  try { ws.close(); } catch {}
  file.end(() => { console.error(`record: ${n} messages, ${why}`, JSON.stringify(counts)); process.exit(0); });
};
ws.onmessage = (ev) => {
  const now = Date.now();
  if (!t0) t0 = now;
  last = now;
  const text = typeof ev.data === 'string' ? ev.data : Buffer.from(ev.data).toString('utf8');
  let m;
  try { m = JSON.parse(text); } catch { m = { t: '_unparsed', raw: text }; }
  counts[m.t] = (counts[m.t] || 0) + 1;
  file.write(JSON.stringify({ at: now - t0, m }) + '\n');
  n++;
  if (!endAt && ((m.t === 'chain' && (m.kind === 'settle' || m.kind === 'abort')) || (m.t === 'event' && m.kind === 'champion'))) endAt = now + 8000;
};
ws.onclose = () => finish('closed');
ws.onerror = (e) => console.error('record: socket error', e.message || '');
const started = Date.now();
const timer = setInterval(() => {
  const now = Date.now();
  if (endAt && now >= endAt) finish('match ended');
  else if (now - last > idleS * 1000) finish(`idle ${idleS}s`);
  else if (now - started > maxS * 1000) finish(`max ${maxS}s`);
}, 500);
