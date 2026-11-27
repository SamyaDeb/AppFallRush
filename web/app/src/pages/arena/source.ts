// The spectator's WebSocket client: /v1/watch/{world}, reconnect with exponential backoff (cap 5 s), resume with
// ?from_beat=<last fully received beat>. Duplicates a resume re-sends are dropped by Playback (beat+tick for frames,
// kind+tick+actor for events; chain / verify are idempotent). Never listens to visibility: a hidden tab keeps its
// socket and buffer (Byte captures the tab).
import { type Msg, parseMessage } from './frames.ts';

export interface WsLike { onopen: ((e: unknown) => void) | null; onmessage: ((e: { data: unknown }) => void) | null; onclose: ((e: unknown) => void) | null; onerror: ((e: unknown) => void) | null; close(): void; readyState: number }
export type WsCtor = new (url: string) => WsLike;
export type Status = 'connecting' | 'open' | 'reconnecting' | 'closed';

export interface SourceOpts {
  url: string;
  onMessage: (m: Msg) => void;
  onStatus?: (s: Status, info: { attempt: number; fromBeat: number | null }) => void;
  WebSocket?: WsCtor;
  /** base / cap of the backoff (ms) */ baseMs?: number; capMs?: number;
  setTimeout?: (f: () => void, ms: number) => unknown;
  clearTimeout?: (h: unknown) => void;
}

/** The stream URL: `?ws=` (a full ws(s) URL; a bare host/origin gets /v1/watch/<world> added), else
 *  ws(s)://<this host>/v1/watch/<world>. The world: `?world=`, else the last path segment. */
export function streamUrl(loc: { protocol: string; host: string; pathname: string; search: string }, defaultGateway?: string | null): { url: string | null; world: string | null } {
  const q = new URLSearchParams(loc.search);
  // '2d' is the hosted fallback's own path (/2d/<world>), never a world id
  const segs = loc.pathname.split('/').filter((s) => s && !/\.html?$/.test(s) && s !== 'arena' && s !== 'watch' && s !== '2d');
  const world = q.get('world') || (segs.length ? decodeURIComponent(segs[segs.length - 1]) : null);
  // hosted (a deploy default exists): ?ws= is ignored, so a crafted link can't point the official page at another gateway
  const ws = defaultGateway || q.get('ws') || null;
  if (ws) {
    if (/\/v1\/watch\/[^/?]+/.test(ws)) return { url: ws, world };
    if (!world) return { url: null, world };
    return { url: `${ws.replace(/\/+$/, '')}/v1/watch/${encodeURIComponent(world)}`, world };
  }
  if (!world) return { url: null, world };
  return { url: `${loc.protocol === 'https:' ? 'wss' : 'ws'}://${loc.host}/v1/watch/${encodeURIComponent(world)}`, world };
}
/** Adds / replaces from_beat on a stream URL. */
export function withFromBeat(url: string, b: number | null): string {
  if (b == null) return url;
  const [base, qs = ''] = url.split('?');
  const q = new URLSearchParams(qs);
  q.set('from_beat', String(b));
  return `${base}?${q.toString()}`;
}
export function backoff(attempt: number, baseMs = 250, capMs = 5000): number { return Math.min(capMs, baseMs * 2 ** Math.max(0, attempt)); }

export class FrameSource {
  private ws: WsLike | null = null;
  private attempt = 0;
  private timer: unknown = null;
  private stopped = false;
  /** the newest beat whose verify / reload arrived (its frames are complete) */
  lastFullBeat: number | null = null;
  status: Status = 'connecting';
  connects = 0;
  private readonly opts: SourceOpts;
  constructor(opts: SourceOpts) { this.opts = opts; }
  start() { this.stopped = false; this.open(); }
  stop() { this.stopped = true; if (this.timer != null) (this.opts.clearTimeout ?? clearTimeout)(this.timer as never); this.ws?.close(); this.set('closed'); }
  private set(s: Status) { this.status = s; this.opts.onStatus?.(s, { attempt: this.attempt, fromBeat: this.lastFullBeat }); }
  private open() {
    const Ctor = this.opts.WebSocket ?? (globalThis as unknown as { WebSocket: WsCtor }).WebSocket;
    const url = withFromBeat(this.opts.url, this.lastFullBeat);
    this.set(this.connects ? 'reconnecting' : 'connecting');
    let ws: WsLike;
    try { ws = new Ctor(url); } catch { this.retry(); return; }
    this.ws = ws;
    this.connects++;
    ws.onopen = () => { this.set('open'); };
    ws.onmessage = (e) => {
      this.attempt = 0; // a message, not just an open: a server that accepts then drops keeps backing off
      const m = parseMessage(typeof e.data === 'string' ? e.data : String(e.data));
      if ((m.t === 'verify' || m.t === 'reload') && (this.lastFullBeat == null || m.beat > this.lastFullBeat)) this.lastFullBeat = m.beat;
      this.opts.onMessage(m);
    };
    ws.onclose = () => { if (this.ws === ws) { this.ws = null; this.retry(); } };
    ws.onerror = () => { /* onclose follows */ };
  }
  private retry() {
    if (this.stopped) return;
    const ms = backoff(this.attempt++, this.opts.baseMs, this.opts.capMs);
    this.set('reconnecting');
    this.timer = (this.opts.setTimeout ?? setTimeout)(() => { this.timer = null; this.open(); }, ms);
  }
}
