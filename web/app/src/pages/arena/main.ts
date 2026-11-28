import { setCluster, UI } from './wording.ts';
// Entry of the Arena spectator page (its own Vite build, its own domain). Picks 3D vs 2D (viewmode.ts), opens the
// frame stream, runs the playback clock. Starts with no click and no audio; never pauses on visibility (Byte
// captures this tab: rendering keeps going on a timer when requestAnimationFrame is throttled).
import './arena.css';
import { Arena2D } from './arena2d.ts';
import { Playback } from './playback.ts';
import { FrameSource, streamUrl } from './source.ts';
import { chooseView, onContextLost } from './viewmode.ts';

const LOSS_KEY = 'arena-gl-losses';

function webglAvailable(): boolean {
  try {
    const c = document.createElement('canvas');
    return !!(c.getContext('webgl2') || c.getContext('webgl'));
  } catch { return false; }
}
function losses(): number { try { return Number(sessionStorage.getItem(LOSS_KEY) || 0); } catch { return 0; } }

/** Hook for the Unity 3D spectator: resolves true once it took over the page. Not built yet → false (2D). */
export async function load3d(_root: HTMLElement, _onContextLost: () => void): Promise<boolean> {
  return false;
}

/** Called by the 3D view on `webglcontextlost`: reload once, then fall back to 2D. */
export function contextLost(): void {
  const r = onContextLost(losses());
  try { sessionStorage.setItem(LOSS_KEY, String(r.losses)); } catch { /* storage blocked: the next load decides again */ }
  if (r.action === 'reload') location.reload();
  else { const u = new URL(location.href); u.searchParams.set('view', '2d'); location.replace(u.toString()); }
}

async function boot() {
  const root = document.getElementById('app')!;
  const q = new URLSearchParams(location.search);
  setCluster(q.get('chain') ?? (window as unknown as { ArenaDefaults?: { chain?: string } }).ArenaDefaults?.chain);
  const choice = chooseView({ param: q.get('view'), webgl: webglAvailable(), contextLosses: losses(), has3d: false });
  root.dataset.view = choice.view; root.dataset.reason = choice.reason;
  if (choice.view === '3d' && (await load3d(root, contextLost))) return;
  start2d(root);
}

function start2d(root: HTMLElement) {
  const { url } = streamUrl(location, (window as unknown as { ArenaDefaults?: { gateway?: string } }).ArenaDefaults?.gateway);
  const view = new Arena2D(root);
  fallbackNote(root, new URLSearchParams(location.search).get('why'));
  const pb = new Playback();
  if (!url) { view.status = 'closed'; view.draw(pb, performance.now()); return; }
  const src = new FrameSource({ url, onMessage: (m) => pb.ingest(m, performance.now()), onStatus: (s) => { view.status = s; } });
  src.start();
  // one render step: advance the clock, draw. rAF when visible; a timer keeps it going when rAF is throttled
  let lastFrame = 0;
  const step = () => { const now = performance.now(); lastFrame = now; pb.advance(now); view.draw(pb, now); };
  const raf = () => { step(); requestAnimationFrame(raf); };
  requestAnimationFrame(raf);
  setInterval(() => { if (performance.now() - lastFrame > 200) step(); }, 100);
  (window as unknown as { __arena?: unknown }).__arena = { pb, src }; // diagnostics (read-only use in tests)
}

/** D3: the 3D page switched here (?why=crash | stalled | load-failed | …): a short note, top centre (never the
 *  bottom-right box Byte covers), gone after 10 s. */
function fallbackNote(root: HTMLElement, why: string | null) {
  if (!why || !/^[a-z-]{2,24}$/.test(why)) return;
  const n = document.createElement('div');
  n.className = 'fallback-note';
  n.dataset.why = why;
  n.textContent = UI.fallback(why);
  root.appendChild(n);
  setTimeout(() => n.remove(), 10000);
}

boot();
