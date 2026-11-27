// 3D vs 2D (doc 08 §7): 2D when `?view=2d`, when WebGL is missing, or once the 3D context was lost twice; the first
// loss reloads the 3D view once. Pure: main.ts feeds it the probe results and the session's loss count.

export type View = '2d' | '3d';
export interface ViewInput { param: string | null; webgl: boolean; contextLosses: number; has3d: boolean }
export interface ViewChoice { view: View; reason: 'forced-2d' | 'forced-3d' | 'no-webgl' | 'context-lost' | 'no-3d-build' | 'webgl' }

export function chooseView(i: ViewInput): ViewChoice {
  const p = (i.param ?? '').toLowerCase();
  if (p === '2d') return { view: '2d', reason: 'forced-2d' };
  if (!i.has3d) return { view: '2d', reason: 'no-3d-build' };
  if (!i.webgl) return { view: '2d', reason: 'no-webgl' };
  if (i.contextLosses >= 2) return { view: '2d', reason: 'context-lost' };
  if (p === '3d') return { view: '3d', reason: 'forced-3d' };
  return { view: '3d', reason: 'webgl' };
}

/** After a WebGL context loss in the 3D view: reload once (losses 1), then fall back to 2D (losses ≥ 2). */
export function onContextLost(lossesSoFar: number): { losses: number; action: 'reload' | 'fallback-2d' } {
  const losses = lossesSoFar + 1;
  return { losses, action: losses >= 2 ? 'fallback-2d' : 'reload' };
}
