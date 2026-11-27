// Which brain a seat uses: llm (with the scripted brain as its fallback / "resting"), scripted, or auto.
import { LlmBrain, sdkMessages, type MessagesApi } from "./brain/llm.js";
import { ScriptedBrain } from "./brain/scripted.js";
import type { Brain, BrainResult } from "./brain/types.js";
import { Budget } from "./budget.js";
import type { Config } from "./config.js";
import type { Metrics } from "./metrics.js";
import type { PersonasFile, SeatProfile } from "./personas.js";

/** Always `auto` (the A/B baseline arm: the engine's default bot in every house seat). */
export class AutoBrain implements Brain {
  readonly kind = "auto";
  async decide(): Promise<BrainResult> {
    return { decision: { intent: "auto" }, source: "auto" };
  }
}

export function makeBudget(c: Config, m: Metrics, log: (o: Record<string, unknown>) => void = () => {}): Budget {
  return new Budget({ maxLlmCalls: c.maxLlmCalls, dailyTokenBudget: c.dailyTokenBudget, dailyUsdCap: c.dailyUsdCap, maxMatchesPerHour: c.maxMatchesPerHour }, log, m, Date.now, `${c.stateDir}/spend-ledger.jsonl`);
}

export function pickBrain(kind: Config["brain"], c: Config, _p: PersonasFile, m: Metrics, budget?: Budget, api?: MessagesApi): (p: SeatProfile) => Brain {
  const scripted = new ScriptedBrain();
  const auto = new AutoBrain();
  if (kind === "auto") return () => auto;
  if (kind === "scripted") return () => scripted;
  if (!api && !c.anthropicKey) throw new Error("HOUSE_BRAIN=llm needs LLM_API_KEY_ANTHROPIC");
  const llm = new LlmBrain(api ?? sdkMessages(c.anthropicKey!.reveal(), c.decisionTimeoutMs), budget ?? makeBudget(c, m), c.fallback);
  llm.onTrip = (why, ms) => {
    m.inc("house_llm_breaker_trips_total", { why: why.split(" ")[0]! });
    process.stderr.write(JSON.stringify({ t: new Date().toISOString(), ev: "llm_breaker_open", why, minutes: ms / 60_000 }) + "\n");
  };
  return () => llm;
}
