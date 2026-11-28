// Arena Spectate (W6) data path, outside Unity's loop: the WebSocket to the gateway's /v1/watch, reconnect with backoff,
// resume from the last fully received beat, and a ring of received messages that C# drains (W6-01: a pull drain of raw
// UTF-8 records; ArenaBridge.jslib `ar_drain` → `ArenaBridge.drain`). The record format is C#'s ArenaRecords:
//   [i32 len][i32 connGen][f64 recvMs][len bytes: the UTF-8 text of ONE gateway message, exactly as received]
// little-endian, packed. Never gated on document.hidden: a hidden tab keeps receiving (only Unity's rendering stops), and
// the ring compacts so it cannot grow without bound while nobody drains it (see `compact`).
// Read-only: the only thing ever sent is {"t":"resume","beat":b}. No secrets: the stream is public.
(function (root) {
  'use strict';
  var KEEP_BEATS = 10;          // frames of the last 10 beats survive compaction (highlight replays, doc 08 §4)
  var COMPACT_AT = 6000;        // compact when this many records wait undrained (≈ 2 min of a Final while hidden)
  var enc = new TextEncoder();

  function now() { return (root.performance && performance.timeOrigin) ? performance.timeOrigin + performance.now() : Date.now(); }

  /** Cheap classification of one message text (no full parse of frames: they are most of the traffic). */
  function classify(text) {
    var t = /"t"\s*:\s*"([a-z_]+)"/.exec(text);
    var b = /"beat"\s*:\s*(-?\d+)/.exec(text);
    return { t: t ? t[1] : '', beat: b ? +b[1] : -1 };
  }

  function Bridge(opts) {
    opts = opts || {};
    this.WS = opts.WebSocket || root.WebSocket;
    this.setTimeout = opts.setTimeout || root.setTimeout.bind(root);
    this.clearTimeout = opts.clearTimeout || root.clearTimeout.bind(root);
    this.random = opts.random || Math.random;
    this.capSeconds = opts.capSeconds || 5;
    this.ring = [];          // {bytes: Uint8Array, gen, at, t, beat}; entries before `head` are drained
    this.head = 0;
    this.state = 0;          // 0 Idle, 1 Connecting, 2 Live, 3 Reconnecting, 4 Closed (C# ArenaLinkState)
    this.lastBeat = -1;      // last beat whose verify / reload arrived
    this.maxBeat = -1;       // highest beat seen on any message
    this.connGen = 0;
    this.attempt = 0;
    this.ws = null;
    this.url = '';
    this.timer = null;
    this.stats = { received: 0, dropped: 0, reconnects: 0, compactions: 0 };
  }

  Bridge.prototype.connect = function (url, fromBeat) {
    this.url = url.replace(/[?&]from_beat=\d+/, '');
    this.state = 1;
    this.open(fromBeat);
  };

  Bridge.prototype.open = function (fromBeat) {
    var self = this;
    var u = this.url + (fromBeat >= 0 ? (this.url.indexOf('?') >= 0 ? '&' : '?') + 'from_beat=' + fromBeat : '');
    var gen = ++this.connGen;
    var ws;
    try { ws = new this.WS(u); } catch (e) { this.retry(); return; }
    this.ws = ws;
    ws.onopen = function () { if (self.ws === ws) self.state = 2; };
    ws.onmessage = function (ev) {
      if (self.ws !== ws || typeof ev.data !== 'string') return;
      self.attempt = 0; // backoff resets only once data flows
      self.push(ev.data, gen);
    };
    ws.onclose = function () { if (self.ws === ws) { self.ws = null; self.retry(); } };
    ws.onerror = function () { /* onclose follows */ };
  };

  Bridge.prototype.retry = function () {
    if (this.state === 4) return;
    this.state = 3;
    var s = Math.min(0.25 * Math.pow(2, Math.min(this.attempt, 10)), this.capSeconds / 1.2) * (1 + 0.2 * this.random());
    this.attempt++;
    this.stats.reconnects++;
    var self = this;
    this.clearTimeout(this.timer);
    // resume from the last fully received beat: the server replays beats ≥ it; ArenaStream drops what it already has
    this.timer = this.setTimeout(function () { self.timer = null; if (self.state !== 4) self.open(self.lastBeat); }, s * 1000);
  };

  Bridge.prototype.push = function (text, gen) {
    var c = classify(text);
    if ((c.t === 'verify' || c.t === 'reload') && c.beat > this.lastBeat) this.lastBeat = c.beat;
    if (c.t !== 'chain' && c.beat > this.maxBeat) this.maxBeat = c.beat;
    this.ring.push({ bytes: enc.encode(text), gen: gen, at: now(), t: c.t, beat: c.beat });
    this.stats.received++;
    // compact at most once per COMPACT_AT/2 new records (when non-frame messages alone exceed the limit, compacting on
    // every push would be quadratic)
    if (this.ring.length - this.head > COMPACT_AT && this.stats.received - (this.lastCompactAt || 0) > COMPACT_AT / 2) { this.lastCompactAt = this.stats.received; this.compact(); }
  };

  /** Undrained backlog (a hidden tab: Unity's loop stopped, the socket did not): keep every non-frame message (small:
   *  events, verify, chain, beat, snapshot/reload) and the frames of the last KEEP_BEATS beats. The view jumps to live on
   *  return, so older frames would only be skipped; the events keep its standings and chain ticker right. */
  Bridge.prototype.compact = function () {
    var floor = this.maxBeat - KEEP_BEATS, rest = this.ring.slice(this.head);
    this.ring = rest.filter(function (r) { return r.t !== 'frame' || r.beat >= floor; });
    this.head = 0;
    this.stats.dropped += rest.length - this.ring.length;
    this.stats.compactions++;
  };

  Bridge.prototype.resume = function (beat) {
    if (this.ws && this.state === 2) this.ws.send(JSON.stringify({ t: 'resume', beat: beat | 0 }));
  };

  Bridge.prototype.close = function () {
    this.state = 4;
    this.clearTimeout(this.timer);
    var ws = this.ws; this.ws = null;
    if (ws) try { ws.close(); } catch (e) { /* closed */ }
  };

  /** Copies whole records, oldest first, into `heap` (a Uint8Array view of [ptr, ptr+cap)), at most maxMsgs. Returns the
   *  bytes written, 0 when nothing waits, or −(size) when the next record alone exceeds cap (C# grows its buffer). */
  Bridge.prototype.drain = function (heap, maxMsgs) {
    var cap = heap.length, w = 0, n = 0;
    var dv = new DataView(heap.buffer, heap.byteOffset, heap.byteLength);
    while (this.head < this.ring.length && n < maxMsgs) {
      var r = this.ring[this.head], size = 16 + r.bytes.length;
      if (w + size > cap) { if (w === 0) return -size; break; }
      dv.setInt32(w, r.bytes.length, true);
      dv.setInt32(w + 4, r.gen, true);
      dv.setFloat64(w + 8, r.at, true);
      heap.set(r.bytes, w + 16);
      w += size; n++;
      this.ring[this.head++] = null;
    }
    this.lastDrainAt = now(); // Unity's loop is alive (ArenaGuard)
    if (this.head === this.ring.length) { this.ring = []; this.head = 0; }
    else if (this.head > 4096) { this.ring = this.ring.slice(this.head); this.head = 0; }
    return w;
  };

  Bridge.prototype.pending = function () { return this.ring.length - this.head; };

  /**
   * D3: the 3D page's crash fallback. Unity halts the whole instance on an uncaught error (A6-spectator §7a: "Uncaught
   * undefined" 3–8 s into a live devnet stream, the page then froze on an empty scene). The template wires:
   *   createUnityInstance({ errorHandler: guard.onUnityError }) → 'crash' (returns true: no alert() box over the stream)
   *   the loader's progress callback → guard.onProgress, its promise → guard.onStarted, and guard.check() every second.
   * check(): before start, no load progress for `loadStallMs` → 'load-stalled'; after start, records wait in the ring
   * while the page is visible and Unity has not drained for `stallMs` → 'stalled' (a halt that never reached the
   * error handler). A hidden tab (Unity's loop stops by design) or a frozen page (timers stop: a gap between checks)
   * restarts the clock instead. `fail` runs `to2d(why)` once.
   */
  function Guard(opts) {
    this.to2d = opts.to2d;
    this.bridge = opts.bridge;
    this.now = opts.now || function () { return Date.now(); };
    this.visible = opts.visible || function () { return !root.document || root.document.visibilityState !== 'hidden'; };
    this.stallMs = opts.stallMs || 15000;
    this.loadStallMs = opts.loadStallMs || 60000;
    this.checkMs = opts.checkMs || 1000;
    this.started = false;
    this.done = false;
    this.why = '';
    this.mark = this.now();     // last sign of life (load progress before start, a drain after)
    this.lastCheck = this.mark;
    this.progress = -1;
    var self = this;
    this.onUnityError = function (message) { self.fail('crash', message); return true; };
  }
  Guard.prototype.fail = function (why, detail) {
    if (this.done) return;
    this.done = true;
    this.why = why;
    if (root.console && detail) root.console.warn('[arena] 3D stopped (' + why + '): ' + String(detail).slice(0, 300));
    this.to2d(why);
  };
  Guard.prototype.onProgress = function (p) { if (p > this.progress) { this.progress = p; this.mark = this.now(); } };
  Guard.prototype.onStarted = function () { this.started = true; this.mark = this.now(); };
  Guard.prototype.check = function () {
    if (this.done) return;
    var t = this.now(), gap = t - this.lastCheck;
    this.lastCheck = t;
    // a frozen / suspended page: nothing ran, Unity included; it gets a fresh window to catch up
    if (gap > 3 * this.checkMs || !this.visible()) { this.mark = t; return; }
    if (!this.started) { if (t - this.mark > this.loadStallMs) this.fail('load-stalled'); return; }
    var d = this.bridge && this.bridge.lastDrainAt || 0;
    if (d > this.mark) this.mark = d;
    if (this.bridge && this.bridge.pending() > 0 && t - this.mark > this.stallMs) this.fail('stalled');
  };

  root.ArenaBridgeClass = Bridge;
  root.ArenaGuard = Guard;
  if (typeof module !== 'undefined' && module.exports) module.exports = { Bridge: Bridge, classify: classify, Guard: Guard };
  else root.ArenaBridge = new Bridge();
})(typeof globalThis !== 'undefined' ? globalThis : this);
