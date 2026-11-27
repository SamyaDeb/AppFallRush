// The LLM brain (doc 07 §4, Step 2). One Messages API call per decision with a fixed JSON-schema output format; the
// reply is validated (intent ∈ legal_intents, arg resolves); invalid → re-ask once with the error; then AUTO.
// API error / refusal / budget exhausted → the scripted brain (labelled scripted / resting), so a seat never stalls.
// The system prompt is cached (cache_control on its block); the per-beat message is the only uncached input.
import Anthropic from "@anthropic-ai/sdk";
import type { Budget } from "../budget.js";
import { INTENT_NAMES } from "../intents.js";
import { systemPrompt, userMessage } from "../prompt.js";
import type { SeatProfile } from "../personas.js";
import { validate, type Decision } from "../validate.js";
import { scriptedDecision } from "./scripted.js";
import type { Brain, BrainResult, DecideCtx, Usage } from "./types.js";

export const DECISION_SCHEMA = {
  type: "object",
  properties: {
    intent: { type: "string", enum: [...INTENT_NAMES] },
    arg: { type: ["string", "null"], description: "rival id / region / route / side / shelf / star word, or null" },
    say: { type: ["string", "null"], description: "radio line, <= 120 chars, or null" },
    thought: { type: "string", description: "your plan, <= 160 chars" },
  },
  required: ["intent", "arg", "say", "thought"],
  additionalProperties: false,
} as const;

/** The part of the SDK client the brain uses (tests inject a fake). */
export interface MessagesApi {
  create(body: Anthropic.MessageCreateParamsNonStreaming, opts: { signal: AbortSignal }): Promise<Anthropic.Message>;
}

export function sdkMessages(apiKey: string, timeoutMs: number): MessagesApi {
  // retries are ours (one re-ask); the SDK's own retries would blow the 6 s budget
  const c = new Anthropic({ apiKey, maxRetries: 0, timeout: timeoutMs });
  return { create: (body, opts) => c.messages.create(body, { signal: opts.signal }) };
}

export function requestFor(p: SeatProfile, system: string, messages: Anthropic.MessageParam[]): Anthropic.MessageCreateParamsNonStreaming {
  const t = p.tier;
  const thinking: Anthropic.ThinkingConfigParam | undefined = t.thinking === "disabled" ? { type: "disabled" } : t.thinking === "between_tools" ? { type: "between_tools" } : undefined;
  return {
    model: t.model,
    max_tokens: t.max_tokens,
    system: [{ type: "text", text: system, cache_control: { type: "ephemeral" } }],
    messages,
    ...(thinking ? { thinking } : {}),
    output_config: { effort: t.effort, format: { type: "json_schema", schema: DECISION_SCHEMA as unknown as Record<string, unknown> } },
  };
}

function textOf(m: Anthropic.Message): string {
  return m.content
    .filter((b): b is Anthropic.TextBlock => b.type === "text")
    .map((b) => b.text)
    .join("");
}

/** Errors that retrying cannot fix soon: the account's usage limit, auth, permission, a missing model. */
export function isAccountError(err: unknown): boolean {
  if (!(err instanceof Anthropic.APIError)) return false;
  const s = err.status ?? 0;
  return s === 401 || s === 403 || s === 404 || (s === 400 && /usage limit|credit balance|billing/i.test(String(err.message)));
}

export class LlmBrain implements Brain {
  readonly kind = "llm";
  private systems = new Map<string, string>();
  /** Circuit breaker: while open, every seat plays the scripted brain ("resting") without calling the API. */
  private openUntil = 0;
  private consecutiveErrors = 0;
  tripReason: string | undefined;
  /** How long the breaker stays open: an account error 30 min, 5 API errors in a row 2 min. */
  static ACCOUNT_OPEN_MS = 30 * 60_000;
  static ERRORS_OPEN_MS = 2 * 60_000;

  constructor(
    private readonly api: MessagesApi,
    private readonly budget: Budget,
    /** "auto": a failure plays AUTO (labelled), never the scripted brain (measurement runs). */
    private readonly fallbackMode: "scripted" | "auto" = "scripted",
  ) {}

  private trip(why: string, ms: number): void {
    if (Date.now() < this.openUntil) return;
    this.openUntil = Date.now() + ms;
    this.tripReason = why;
    this.onTrip?.(why, ms);
  }

  /** Called once each time the breaker opens (main wires it to the log / metrics). */
  onTrip?: (why: string, ms: number) => void;

  system(p: SeatProfile): string {
    let s = this.systems.get(p.seat);
    if (!s) this.systems.set(p.seat, (s = systemPrompt(p)));
    return s;
  }

  async decide(ctx: DecideCtx): Promise<BrainResult> {
    const { profile: p, view: v } = ctx;
    const usage: Usage = { model: p.tier.model, input: 0, output: 0, cacheRead: 0, cacheWrite: 0, latencyMs: 0, calls: 0, invalid: 0 };
    const fallback = (source: "scripted" | "resting", note: string): BrainResult =>
      this.fallbackMode === "auto" ? { decision: { intent: "auto" }, source: "auto", usage, note: `${source}: ${note}` } : { decision: scriptedDecision(p, v), source, usage, note };
    if (Date.now() < this.openUntil) return fallback("resting", `llm paused: ${this.tripReason}`);
    const messages: Anthropic.MessageParam[] = [{ role: "user", content: userMessage(v, ctx.memory) }];
    const system = this.system(p);
    // worst-case estimate of one call: the whole prompt uncached + max_tokens out (≈ 2.2 chars per token)
    const est = ((system.length + JSON.stringify(messages).length + 600) / 2.2 * p.tier.price.input + p.tier.max_tokens * p.tier.price.output) / 1e6;
    for (let attempt = 0; attempt < 2; attempt++) {
      const gate = this.budget.allow(p.seat, est);
      if (!gate.ok) return fallback("resting", gate.why);
      const t0 = Date.now();
      let m: Anthropic.Message;
      try {
        m = await this.api.create(requestFor(p, system, messages), { signal: ctx.signal });
      } catch (err) {
        usage.latencyMs += Date.now() - t0;
        // a 4xx is not billed; an abort, a 5xx or a network error may have been: charge those at the estimate
        const status = err instanceof Anthropic.APIError ? (err.status ?? 0) : 0;
        if (status >= 400 && status < 500) this.budget.release(p.seat, est, false);
        else this.budget.release(p.seat, est, true);
        if (ctx.signal.aborted) return { decision: { intent: "auto" }, source: "auto", usage, note: "timeout" };
        const name = err instanceof Anthropic.APIError ? `api ${err.status ?? "?"}` : "network";
        this.consecutiveErrors++;
        if (isAccountError(err)) this.trip(`account (${name})`, LlmBrain.ACCOUNT_OPEN_MS);
        else if (this.consecutiveErrors >= 5) this.trip(`${this.consecutiveErrors} errors in a row (${name})`, LlmBrain.ERRORS_OPEN_MS);
        return fallback("scripted", `llm error (${name})`);
      }
      usage.latencyMs += Date.now() - t0;
      this.consecutiveErrors = 0;
      usage.calls++;
      usage.input += m.usage.input_tokens;
      usage.output += m.usage.output_tokens;
      usage.cacheRead += m.usage.cache_read_input_tokens ?? 0;
      usage.cacheWrite += m.usage.cache_creation_input_tokens ?? 0;
      this.budget.record(p.seat, { input: m.usage.input_tokens, output: m.usage.output_tokens, cacheRead: m.usage.cache_read_input_tokens ?? 0, cacheWrite: m.usage.cache_creation_input_tokens ?? 0 }, p.tier.price, est);
      if (m.stop_reason === "refusal") return fallback("scripted", "refusal");
      const text = textOf(m);
      let raw: unknown;
      let error: string | undefined;
      try {
        raw = JSON.parse(text);
      } catch {
        error = m.stop_reason === "max_tokens" ? "reply was cut off; keep thought and say short" : "reply was not valid JSON";
      }
      if (!error) {
        const r = validate(raw, v);
        if (r.ok) return { decision: r.decision as Decision, source: "llm", usage };
        error = r.error;
      }
      usage.invalid++;
      if (attempt === 0) {
        if (ctx.deadlineAt !== undefined && ctx.deadlineAt - Date.now() < p.tier.reask_min_ms) return { decision: { intent: "auto" }, source: "auto", usage, note: "invalid, no time to re-ask" };
        messages.push({ role: "assistant", content: text.slice(0, 600) || "(empty)" }, { role: "user", content: `That decision was refused: ${error}. Reply again with a legal decision.` });
      }
    }
    return { decision: { intent: "auto" }, source: "auto", usage, note: "invalid twice" };
  }
}
