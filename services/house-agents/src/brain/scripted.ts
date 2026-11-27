// The scripted brain (W5-05): deterministic heuristics. It is the loop's test brain before any LLM call, the fallback
// when the LLM budget is spent ("resting"), and the kill switch (every house seat scripted, still labelled HOUSE).
//
// Each mode has a SOLID default taken from the A1 QA table (docs/proof/A1-intents.md §4, 50 seeds per arm):
//   race     all_in            (61.2 s, falls 0.13 vs AUTO 0.33, qualified 0.87 vs 0.85)
//   survival spiral left       (qualified 0.63 vs AUTO 0.46)
//   skill    rob <carrier>     (qualified 0.80 vs 0.50) when someone carries stars, else hunt_star golden (0.53)
//   final    take_shelf upper  when on the lower shelf (lower ranks below upper), else hold_ground (0.18 vs 0.17)
// With probability flair × 0.5 (rolled once per seat and round) the seat plays one of its persona's tendencies that
// is not below AUTO in A1 (personas.yaml). Deterministic on (seat, round, view).
import { belowAuto, byName, type Mode } from "../intents.js";
import { fnv1a, type SeatProfile } from "../personas.js";
import { aliveRivals, type PlayerView, type Rival } from "../stateview.js";
import { validate, type Decision } from "../validate.js";
import type { Brain, BrainResult, DecideCtx } from "./types.js";

function num(x: unknown): number | undefined {
  return typeof x === "number" && Number.isFinite(x) ? x : undefined;
}

function facts(v: PlayerView, mode: string): Record<string, unknown> {
  const f = v.round_facts?.[mode];
  return f && typeof f === "object" ? (f as Record<string, unknown>) : {};
}

export function pickRival(v: PlayerView, picker: string): Rival | undefined {
  const rs = aliveRivals(v);
  if (!rs.length) return undefined;
  const byDist = [...rs].sort((a, b) => (num(a.distance_m) ?? 1e9) - (num(b.distance_m) ?? 1e9) || a.id.localeCompare(b.id));
  switch (picker) {
    case "@leader":
      return [...rs].sort((a, b) => (num(a.rank) ?? 99) - (num(b.rank) ?? 99) || (num(b.score) ?? 0) - (num(a.score) ?? 0) || a.id.localeCompare(b.id))[0];
    case "@carrier": {
      const cs = facts(v, "skill")["carriers"];
      const ids = Array.isArray(cs) ? cs.filter((x): x is string => typeof x === "string") : [];
      for (const id of ids) {
        const r = rs.find((x) => x.id === id);
        if (r) return r;
      }
      return undefined;
    }
    case "@chaser":
    case "@nearest":
    default:
      return byDist[0];
  }
}

/** Resolves a tendency string ("rob @carrier", "take_route safe", "all_in") into a decision, or undefined. */
export function resolveTendency(v: PlayerView, t: string): Decision | undefined {
  const [name, arg] = t.trim().split(/\s+/);
  if (!name) return undefined;
  const d = byName(name);
  if (!d) return undefined;
  let a: string | undefined = arg;
  if (d.arg === "rival") a = pickRival(v, arg ?? "@nearest")?.id;
  if (d.arg !== "none" && !a) return undefined;
  const r = validate({ intent: name, arg: a }, v);
  return r.ok ? r.decision : undefined;
}

export function solidDefault(v: PlayerView): Decision {
  const mode = v.mode as Mode | undefined;
  const tryAll = (ts: string[]): Decision => {
    for (const t of ts) {
      const d = resolveTendency(v, t);
      if (d) return d;
    }
    return { intent: "auto" };
  };
  switch (mode) {
    case "race":
      return tryAll(["all_in", "take_route fast"]);
    case "survival":
      return tryAll(["spiral left", "rush_checkpoint"]);
    case "skill":
      return tryAll(["rob @carrier", "hunt_star golden"]);
    case "final": {
      const shelf = facts(v, "final")["your_shelf"];
      return tryAll(shelf === "lower" ? ["take_shelf upper", "hold_ground"] : ["hold_ground"]);
    }
    default:
      return { intent: "auto" };
  }
}

export function scriptedDecision(p: SeatProfile, v: PlayerView): Decision {
  const mode = v.mode as Mode | undefined;
  const solid = solidDefault(v);
  if (!mode || !(mode in p.persona.tendencies)) return solid;
  // one roll per seat and round (W5-06): a seat plays its flavour pick for the whole round or not at all, like the A1
  // arms that measured them; moves below AUTO in A1 are never picked
  const roll = (fnv1a(`${p.seat}:${v.round ?? 0}`) % 10_000) / 10_000;
  if (roll < p.flair * 0.5) {
    const ts = p.persona.tendencies[mode].filter((t) => {
      const [n, a] = t.split(/\s+/);
      return n !== undefined && !belowAuto(n, a?.startsWith("@") ? undefined : a);
    });
    const t = ts.length ? ts[fnv1a(`${p.seat}:${v.round ?? 0}:t`) % ts.length] : undefined;
    const d = t ? resolveTendency(v, t) : undefined;
    if (d) return d;
  }
  return solid;
}

export class ScriptedBrain implements Brain {
  readonly kind = "scripted";
  constructor(private readonly resting = false) {}
  async decide(ctx: DecideCtx): Promise<BrainResult> {
    const d = scriptedDecision(ctx.profile, ctx.view);
    return { decision: { ...d, thought: `${this.resting ? "resting" : "scripted"}: ${d.intent}${d.arg ? ` ${d.arg}` : ""}` }, source: this.resting ? "resting" : "scripted" };
  }
}
