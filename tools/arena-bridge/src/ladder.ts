// The crank budget ladder and the stuck verdict (program-gated.md §11, tools/keeper/crank.ts; CP ruling):
// - cranks start at budget 6000; a **landed** crank that ran out of compute (ComputationalBudgetExceeded) at the current
//   rung moves the ladder one rung down (6000 → 4500 → 2250 → 1000) and the caller resends at once;
// - any World progress (tick:part changed) puts the ladder back to 6000 ("the next crank starts at 6000 again");
// - **stuck** only when, at one progress key, every rung down to 1000 landed and ran out of compute, the 1000 rung
//   `confirm1000` times. RPC errors, expired blockhashes, cranks that never land or landed fine are never evidence.
// Unique signatures without touching the CU limit: the budget argument moves by < 64 work units (the slice size never
// changes the simulation, program-gated.md §6 step 2); the CU limit stays 1.4M on every crank.
export const BUDGETS = [6000, 4500, 2250, 1000] as const;
export const CRANK_CU = 1_400_000;
export const NONCES = 64;

export class Ladder {
  level = 0;
  key: string;
  private outAt = [0, 0, 0, 0];
  readonly confirm1000: number;
  /** counters for the proof */
  drops = 0;
  lowest = 0;
  cuOuts = [0, 0, 0, 0];
  constructor(key: string, confirm1000 = 2) { this.key = key; this.confirm1000 = confirm1000; }

  /** 64 variants per rung (B, v1.2 §14 Q1: a budget change never changes the World); the crank lane refreshes its
   * blockhash every 64 signatures, so no two cranks are byte-identical. */
  budget(nonce: number) { return BUDGETS[this.level] - (nonce % NONCES); }

  /** The World moved: back to the top rung. Returns true when the key changed. */
  progress(key: string): boolean {
    if (key === this.key) return false;
    this.key = key;
    this.level = 0;
    this.outAt = [0, 0, 0, 0];
    return true;
  }

  /** A crank sent at `level` while the World was at `keyAtSend` landed; `cuExceeded` = it ran out of compute.
   * Returns "down" (resend one rung lower now), "stuck" (the verdict) or null. */
  landed(level: number, keyAtSend: string, cuExceeded: boolean): "down" | "stuck" | null {
    if (!cuExceeded) return null;
    this.cuOuts[level]++;
    if (keyAtSend !== this.key) return null; // evidence about a World state that is gone
    this.outAt[level]++;
    if (this.outAt.every((n, i) => n >= (i === 3 ? this.confirm1000 : 1))) return "stuck";
    if (level === this.level && this.level < BUDGETS.length - 1) {
      this.level++;
      this.drops++;
      this.lowest = Math.max(this.lowest, this.level);
      return "down";
    }
    return null;
  }
}
