// R5 harness kill planning (A4 §9.6 item 3), pure so test/r5-harness.test.ts can pin it.
//
// `--kill mid-beat` must SIGKILL the bridge while a beat's commits are partly on chain (dry run killmid landed before
// any commit: mask 0). The driver splits the beat's live seats in two; the gateway commits every seat at once, so the
// held-back group's commit jobs are parked by the commit-hold proxy (proxy.ts) between gateway and bridge. The driver
// waits until the chain's commit mask shows some of the first group and none of the held-back group (a partial mask of
// THIS beat: a stale mask of the previous beat would carry held-back bits too), kills, restarts the bridge and releases
// the parked commits to it. When no partial mask is seen in time (or the beat has fewer than 2 live seats) the kill
// moves to the next decision beat; after `maxTries` beats it gives up and the run records that (never a kill with mask 0).
//
// `--kill` with `--rounds full`: the kill beat is drawn from a window that fits the match length: final_only has
// 26-42 decision beats, a full League 135-150, so the default window of a full run reaches into round 2-3 (eliminated
// seats, fewer live seats) instead of always round 1. R5_KILL_FROM / R5_KILL_TO override both.

export type Rounds = "full" | "final_only";

/** Decision-beat window [from, to] (1-based count of decision beats) the kill beat is drawn from. */
export function killWindow(rounds: Rounds, env: Record<string, string | undefined> = {}): [number, number] {
  const def: [number, number] = rounds === "full" ? [3, 60] : [3, 12];
  const from = env.R5_KILL_FROM ? Number(env.R5_KILL_FROM) : def[0];
  const to = env.R5_KILL_TO ? Number(env.R5_KILL_TO) : Math.max(from, def[1]);
  if (!Number.isInteger(from) || !Number.isInteger(to) || from < 1 || to < from) throw new Error("R5_KILL_FROM / R5_KILL_TO: 1 <= from <= to");
  return [from, to];
}

/** The decision beat (count) to kill at, drawn with `r` in [0, 1). */
export function killBeat(rounds: Rounds, r: () => number, env: Record<string, string | undefined> = {}): number {
  const [from, to] = killWindow(rounds, env);
  return from + Math.floor(r() * (to - from + 1));
}

/** Splits the beat's live seat slots: `first` acts before the kill, `held` after. Null below 2 live seats. */
export function splitForKill(slots: number[], r: () => number): { first: number[]; held: number[] } | null {
  const s = [...new Set(slots)].sort((a, b) => a - b);
  if (s.length < 2) return null;
  // seeded shuffle, then half (at least one on each side)
  for (let i = s.length - 1; i > 0; i--) { const j = Math.floor(r() * (i + 1)); [s[i], s[j]] = [s[j], s[i]]; }
  const n = Math.max(1, Math.min(s.length - 1, Math.floor(s.length / 2)));
  return { first: s.slice(0, n).sort((a, b) => a - b), held: s.slice(n).sort((a, b) => a - b) };
}

export const bitsOf = (slots: number[]) => slots.reduce((m, s) => m | (1 << s), 0);

export interface ChainBeat { commitMask: number; beat: number; advanced?: boolean }
/** The chain shows a partial commit mask of `beat`: the arena's open beat is `beat` (the gateway's beat while it
 * decides = Arena.beat), some of `first` committed, none of `held`, not advanced yet. */
export function partialCommit(chain: ChainBeat | null | undefined, beat: number, first: number[], held: number[]): boolean {
  if (!chain || chain.advanced || chain.beat !== beat) return false;
  const f = bitsOf(first), h = bitsOf(held);
  return (chain.commitMask & f) !== 0 && (chain.commitMask & h) === 0;
}

/** Polls `read` until `partialCommit` holds (true) or `timeoutMs` passes (false). */
export async function waitPartial(read: () => ChainBeat | null | undefined, beat: number, first: number[], held: number[], timeoutMs: number, everyMs = 10): Promise<boolean> {
  const t0 = Date.now();
  for (;;) {
    if (partialCommit(read(), beat, first, held)) return true;
    if (Date.now() - t0 >= timeoutMs) return false;
    await new Promise((r) => setTimeout(r, everyMs));
  }
}
