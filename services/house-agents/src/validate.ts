// Decision validation against the StateView (doc 07 §4): intent ∈ legal_intents, the arg resolves, text limits.
// Mirrors the gateway's `intents::parse` checks that can be made from a view; the gateway re-checks with the World
// (`intent_valid`) and refuses with a readable sentence, which the runner logs.
import { z } from "zod";
import { byName, wordsOf, type ArgKind } from "./intents.js";
import { aliveRivals, type PlayerView } from "./stateview.js";

export const SAY_MAX = 120;
export const THOUGHT_MAX = 160;

/** What a brain returns. `arg` is a word (rival id / region / route / side / shelf / star), never a slot number. */
export interface Decision {
  intent: string;
  arg?: string | undefined;
  say?: string | undefined;
  thought?: string | undefined;
}

/** The raw shape an LLM must produce (before legality checks). Lengths are checked, not trusted to the schema. */
export const RawDecision = z.object({
  intent: z.string().min(1).max(32),
  arg: z.string().max(32).nullable().optional(),
  say: z.string().nullable().optional(),
  thought: z.string().nullable().optional(),
});

export type Validation = { ok: true; decision: Decision } | { ok: false; error: string };

function noneArg(a: string | null | undefined): string | undefined {
  const t = a?.trim();
  return !t || t === "{{arg}}" || t.toLowerCase() === "none" || t.toLowerCase() === "null" ? undefined : t;
}

/** Validates a raw reply against `v`. Text that is too long is an error (re-ask) only for the move fields; say /
 *  thought are cut by moderation later, never a reason to lose the move. */
export function validate(raw: unknown, v: PlayerView): Validation {
  const p = RawDecision.safeParse(raw);
  if (!p.success) return { ok: false, error: `reply must be {intent, arg?, say?, thought?}: ${p.error.issues.map((i) => `${i.path.join(".")} ${i.message}`).join("; ")}` };
  const intent = p.data.intent.trim();
  const legal = v.legal_intents.map((l) => l.name);
  if (intent !== "auto" && !legal.includes(intent)) return { ok: false, error: `"${intent}" is not legal now; legal: ${legal.join(", ")}` };
  const arg = noneArg(p.data.arg);
  const out: Decision = { intent, say: p.data.say ?? undefined, thought: p.data.thought ?? undefined };
  if (intent === "auto") return { ok: true, decision: out };
  const kind = (v.legal_intents.find((l) => l.name === intent)?.arg_kind ?? byName(intent)?.arg ?? "none") as ArgKind;
  const r = resolveArg(kind, arg, v);
  if (!r.ok) return { ok: false, error: `${intent} ${r.error}` };
  if (r.arg !== undefined) out.arg = r.arg;
  return { ok: true, decision: out };
}

function resolveArg(kind: ArgKind, arg: string | undefined, v: PlayerView): { ok: true; arg?: string } | { ok: false; error: string } {
  if (kind === "none") return { ok: true };
  if (kind === "rival") {
    const ids = aliveRivals(v).map((r) => r.id);
    if (!arg || !ids.includes(arg)) return { ok: false, error: `needs an alive rival id; alive rivals: ${ids.join(", ") || "none"}` };
    return { ok: true, arg };
  }
  const ws = wordsOf(kind);
  const hit = arg ? ws.find((w) => w.toLowerCase() === arg.toLowerCase()) : undefined;
  if (!hit) return { ok: false, error: `needs one of: ${ws.join(", ")}` };
  return { ok: true, arg: hit };
}
