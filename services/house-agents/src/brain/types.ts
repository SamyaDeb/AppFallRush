import type { SeatProfile } from "../personas.js";
import type { PlayerView } from "../stateview.js";
import type { Decision } from "../validate.js";
import type { Memory } from "../memory.js";

export type Source = "llm" | "scripted" | "auto" | "resting";

export interface DecideCtx {
  profile: SeatProfile;
  view: PlayerView;
  memory: Memory;
  /** Aborts when the per-decision timeout fires; brains must stop work and return. */
  signal: AbortSignal;
  /** Epoch ms when the decision must be done (the timeout); a brain skips a re-ask that cannot fit. */
  deadlineAt?: number;
}

export interface Usage {
  model: string;
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
  latencyMs: number;
  calls: number;
  invalid: number;
}

export interface BrainResult {
  decision: Decision;
  source: Source;
  usage?: Usage;
  /** Why the brain fell back (invalid twice, refusal, API error); for logs and metrics, never sent to the gateway. */
  note?: string;
}

export interface Brain {
  readonly kind: string;
  decide(ctx: DecideCtx): Promise<BrainResult>;
}
