// HOUSE_* / ARENA_* configuration from the environment. Secrets (ARENA_SERVICE_TOKEN, LLM_API_KEY_ANTHROPIC) are read
// here and kept in a Secret wrapper whose toString / toJSON / inspect never show the value.
import { inspect } from "node:util";
import { z } from "zod";

export class Secret {
  readonly #v: string;
  constructor(v: string) {
    this.#v = v;
  }
  reveal(): string {
    return this.#v;
  }
  toString(): string {
    return "<redacted>";
  }
  toJSON(): string {
    return "<redacted>";
  }
  [inspect.custom](): string {
    return "<redacted>";
  }
}

const Env = z.object({
  ARENA_GATEWAY_URL: z.url().default("http://127.0.0.1:8790"),
  ARENA_SERVICE_TOKEN: z.string().min(16),
  LLM_API_KEY_ANTHROPIC: z.string().optional(),
  HOUSE_BRAIN: z.enum(["llm", "scripted", "auto"]).default("scripted"),
  HOUSE_PERSONAS_FILE: z.string().default("personas.yaml"),
  HOUSE_DECISION_TIMEOUT_MS: z.coerce.number().int().min(500).max(9_000).default(6_000),
  HOUSE_DEADLINE_MARGIN_MS: z.coerce.number().int().min(200).max(5_000).default(1_200),
  HOUSE_METRICS_BIND: z.string().default("127.0.0.1:8791"),
  HOUSE_MAX_MATCHES_PER_HOUR: z.coerce.number().int().min(0).default(6),
  /** Per agent seat (persona copy), tokens in + out per UTC day. */
  HOUSE_DAILY_TOKEN_BUDGET: z.coerce.number().int().min(0).default(400_000),
  /** Global, all seats and the caster, USD per UTC day. */
  HOUSE_DAILY_USD_CAP: z.coerce.number().min(0).default(5),
  /** Hard ceiling on LLM calls for this process (smoke tests: 50). 0 = no ceiling beyond the USD cap. */
  HOUSE_MAX_LLM_CALLS: z.coerce.number().int().min(0).default(50),
  HOUSE_STATE_DIR: z.string().default("runs"),
  HOUSE_LOG: z.enum(["json", "quiet"]).default("json"),
  /** What an LLM seat plays when the LLM cannot answer (API error, refusal, budget, breaker): the scripted brain
   *  (production default, the kill switch) or plain AUTO (measurement runs: every failure shows as AUTO). */
  HOUSE_FALLBACK: z.enum(["scripted", "auto"]).default("scripted"),
});

export interface Config {
  gatewayUrl: string;
  serviceToken: Secret;
  anthropicKey?: Secret;
  brain: "llm" | "scripted" | "auto";
  personasFile: string;
  decisionTimeoutMs: number;
  deadlineMarginMs: number;
  metricsBind: string;
  maxMatchesPerHour: number;
  dailyTokenBudget: number;
  dailyUsdCap: number;
  maxLlmCalls: number;
  stateDir: string;
  log: "json" | "quiet";
  fallback: "scripted" | "auto";
}

export function loadConfig(env: NodeJS.ProcessEnv = process.env): Config {
  const r = Env.safeParse(env);
  if (!r.success) {
    // never echo values: only the names of the bad variables
    throw new Error(`bad environment: ${r.error.issues.map((i) => i.path.join(".")).join(", ")}`);
  }
  const e = r.data;
  const c: Config = {
    gatewayUrl: e.ARENA_GATEWAY_URL.replace(/\/$/, ""),
    serviceToken: new Secret(e.ARENA_SERVICE_TOKEN),
    brain: e.HOUSE_BRAIN,
    personasFile: e.HOUSE_PERSONAS_FILE,
    decisionTimeoutMs: e.HOUSE_DECISION_TIMEOUT_MS,
    deadlineMarginMs: e.HOUSE_DEADLINE_MARGIN_MS,
    metricsBind: e.HOUSE_METRICS_BIND,
    maxMatchesPerHour: e.HOUSE_MAX_MATCHES_PER_HOUR,
    dailyTokenBudget: e.HOUSE_DAILY_TOKEN_BUDGET,
    dailyUsdCap: e.HOUSE_DAILY_USD_CAP,
    maxLlmCalls: e.HOUSE_MAX_LLM_CALLS,
    stateDir: e.HOUSE_STATE_DIR,
    log: e.HOUSE_LOG,
    fallback: e.HOUSE_FALLBACK,
  };
  if (e.LLM_API_KEY_ANTHROPIC) c.anthropicKey = new Secret(e.LLM_API_KEY_ANTHROPIC);
  if (c.brain === "llm" && !c.anthropicKey) throw new Error("HOUSE_BRAIN=llm needs LLM_API_KEY_ANTHROPIC (env file outside git, chmod 600)");
  return c;
}
