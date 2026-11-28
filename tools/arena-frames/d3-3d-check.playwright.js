// D3 browser check of the 3D spectator (Playwright; the page function form that the Playwright MCP tool
// `browser_run_code_unsafe { filename }` runs, or `await check(page)` from any Playwright script). Results: A6-spectator §7b.
//   1. no-throw: plays the page with CDP "pause on ALL exceptions" and counts IL2CPP throws (Il2CppExceptionWrapper),
//      caught or not. The WebGL player had exception support None: one CAUGHT throw (Unity's instance layout lookup in
//      Graphics.RenderMeshInstanced<Matrix4x4>, the Final's lids) halted the page. Pass = 0 throws, Unity alive.
//   2. crash fallback: makes Unity's main loop throw (the bridge's drain, called from C# every frame, throws once) →
//      the page must be on /2d/?…&why=crash (same world) with the note, within 5 s, and with no alert() box.
// Before running: node tools/arena-frames/unpack.mjs; serve the stream: node tools/arena-frames/serve.mjs
// tools/arena-frames/rec-v11/devnet-ended-final.jsonl --port 8798; serve the assembled site (3D at /, /2d/) on BASE.
// Env-free: edit BASE / WS / WORLD below (a hosted page ignores ?ws=: point WS at its own gateway).
async (page) => {
  const BASE = globalThis.D3_BASE || 'http://127.0.0.1:8852';
  const WS = globalThis.D3_WS || 'ws://127.0.0.1:8798';
  const WORLD = globalThis.D3_WORLD || 'w-2f21ff215ba447ac';
  const PLAY_MS = globalThis.D3_PLAY_MS || 40000;
  const out = {};
  let alerts = 0;
  page.on('dialog', (d) => { alerts++; d.dismiss().catch(() => {}); });

  // 1. no-throw
  const cdp = await page.context().newCDPSession(page);
  let il2cpp = 0; const first = [];
  await cdp.send('Debugger.enable');
  cdp.on('Debugger.paused', async (ev) => {
    try {
      const d = String((ev.data && (ev.data.description || ev.data.className)) || '');
      if (/Il2CppExceptionWrapper|Il2Cpp/.test(d)) { il2cpp++; if (first.length < 2) first.push(ev.callFrames.slice(0, 24).map((f) => f.functionName).filter(Boolean).join(' < ')); }
    } finally { await cdp.send('Debugger.resume').catch(() => {}); }
  });
  await page.goto('about:blank');
  await cdp.send('Debugger.setPauseOnExceptions', { state: 'all' });
  await page.goto(`${BASE}/arena/${WORLD}?ws=${encodeURIComponent(WS)}`);
  await page.waitForTimeout(PLAY_MS);
  await cdp.send('Debugger.setPauseOnExceptions', { state: 'none' });
  await cdp.detach();
  const st = await page.evaluate(() => ({ url: location.pathname, unity: !!window.ArenaUnity, stats: window.ArenaBridge && window.ArenaBridge.stats }));
  out.noThrow = { il2cppThrows: il2cpp, first, alerts, ...st, pass: il2cpp === 0 && alerts === 0 && st.unity && st.url.startsWith('/arena/') };

  // 2. crash fallback
  await page.goto(`${BASE}/arena/${WORLD}?ws=${encodeURIComponent(WS)}`);
  await page.waitForFunction(() => !!window.ArenaUnity, null, { timeout: 120000 });
  await page.waitForTimeout(3000);
  const t0 = Date.now();
  await page.evaluate(() => { const b = window.ArenaBridge, d = b.drain; b.drain = function () { b.drain = d; throw new Error('d3 injected crash'); }; });
  await page.waitForURL(/\/2d\/\?.*why=crash/, { timeout: 15000 }).catch(() => {});
  const ms = Date.now() - t0;
  const url = page.url();
  const note = await page.locator('.fallback-note').textContent({ timeout: 5000 }).catch(() => null);
  const q = new URL(url).searchParams;
  out.crashFallback = { url, ms, note, alerts, pass: /\/2d\//.test(url) && q.get('why') === 'crash' && q.get('world') === WORLD && !!note && ms < 5000 && alerts === 0 };
  return out;
}
