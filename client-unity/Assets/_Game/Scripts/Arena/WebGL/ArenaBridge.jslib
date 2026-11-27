// Arena Spectate (W6-01): the C# side's view of arena-bridge.js (globalThis.ArenaBridge, loaded by the ArenaSpectate
// WebGL template). Synchronous polls only; the socket, reconnect and ring live in JS outside Unity's loop. The import
// settings (.meta) limit this file to WebGL builds with FALLRUSH_ARENA, so the main game's WebGL build never links it.
mergeInto(LibraryManager.library, {
  ar_connect: function (urlPtr, fromBeat) { if (window.ArenaBridge) window.ArenaBridge.connect(UTF8ToString(urlPtr), fromBeat); },
  ar_resume: function (beat) { if (window.ArenaBridge) window.ArenaBridge.resume(beat); },
  ar_close: function () { if (window.ArenaBridge) window.ArenaBridge.close(); },
  // IArenaClock time base: Unix epoch ms, the same base as the records' recvMs
  ar_now: function () { return performance.timeOrigin + performance.now(); },
  ar_state: function () { return window.ArenaBridge ? window.ArenaBridge.state : 0; },
  ar_last_beat: function () { return window.ArenaBridge ? window.ArenaBridge.lastBeat : -1; },
  ar_conn_gen: function () { return window.ArenaBridge ? window.ArenaBridge.connGen : 0; },
  // records [i32 len][i32 connGen][f64 recvMs][utf8] into the C# byte[] (a fresh HEAPU8 view each call: memory growth)
  ar_drain: function (ptr, cap, maxMsgs) { return window.ArenaBridge ? window.ArenaBridge.drain(HEAPU8.subarray(ptr, ptr + cap), maxMsgs) : 0; },
  ar_pending: function () { return window.ArenaBridge ? window.ArenaBridge.pending() : 0; },
  // the page's ?ws= / ?world= (the template resolves them, defaulting to the page host)
  ar_cluster: function () {
    var v = (window.ArenaConfig && window.ArenaConfig.chain) || '';
    var n = lengthBytesUTF8(v) + 1, b = _malloc(n); stringToUTF8(v, b, n); return b;
  },
  ar_gfx: function () {
    var v = (window.ArenaConfig && window.ArenaConfig.gfx) || '';
    var n = lengthBytesUTF8(v) + 1, b = _malloc(n); stringToUTF8(v, b, n); return b;
  },
  ar_watch_url: function () {
    var v = (window.ArenaConfig && window.ArenaConfig.watchUrl) || '';
    var n = lengthBytesUTF8(v) + 1, b = _malloc(n); stringToUTF8(v, b, n); return b;
  },
});
