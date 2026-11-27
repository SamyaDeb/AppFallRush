// personas.yaml → typed profiles; seat id (`house-<persona>[-n]`, gateway src/roster.rs) → SeatProfile.
import { readFileSync } from "node:fs";
import { parse } from "yaml";
import { z } from "zod";
import { byName, wordsOf, type Mode } from "./intents.js";

const Tier = z.object({
  model: z.string().min(1),
  effort: z.enum(["low", "medium", "high"]).default("low"),
  thinking: z.enum(["disabled", "between_tools", "adaptive"]).default("adaptive"),
  max_tokens: z.number().int().min(64).max(4000).default(400),
  /** A re-ask is made only if at least this much time is left (≈ the tier's p95; W5-01). */
  reask_min_ms: z.number().int().min(0).default(3_000),
  /** USD per million tokens (input, output, cache read, cache write), for the budget caps and the cost table. */
  price: z.object({ input: z.number(), output: z.number(), cacheRead: z.number(), cacheWrite: z.number() }),
});
export type Tier = z.infer<typeof Tier>;

const Tend = z.object({ race: z.array(z.string()), survival: z.array(z.string()), skill: z.array(z.string()), final: z.array(z.string()) });

const Persona = z.object({
  name: z.string(),
  tier: z.string(),
  flair: z.number().min(0).max(1),
  voice: z.string().max(700),
  tendencies: Tend,
});
export type Persona = z.infer<typeof Persona>;

const Variant = z.object({ tag: z.string(), flair_offset: z.number().min(-1).max(1), line: z.string().max(200) });

export const PersonasFile = z.object({
  tiers: z.record(z.string(), Tier),
  caster: z.object({ tier: z.string(), name: z.string() }),
  variants: z.record(z.string(), Variant).default({}),
  personas: z.record(z.string(), Persona),
});
export type PersonasFile = z.infer<typeof PersonasFile>;

export const RIVAL_PICKERS = ["@nearest", "@leader", "@carrier", "@chaser"] as const;

/** Checks that every tendency names a real intent of its mode with a valid arg (the Step 0 map). Returns errors. */
export function checkTendencies(f: PersonasFile): string[] {
  const errs: string[] = [];
  for (const [id, p] of Object.entries(f.personas)) {
    if (!f.tiers[p.tier]) errs.push(`${id}: unknown tier ${p.tier}`);
    for (const mode of ["race", "survival", "skill", "final"] as Mode[]) {
      for (const t of p.tendencies[mode]) {
        const [name, arg] = t.split(/\s+/);
        const d = name ? byName(name) : undefined;
        if (!d) errs.push(`${id}.${mode}: "${t}" is not an intent`);
        else if (d.mode !== mode) errs.push(`${id}.${mode}: ${name} is a ${d.mode} intent`);
        else if (d.arg === "none" && arg) errs.push(`${id}.${mode}: ${name} takes no arg`);
        else if (d.arg === "rival" && !(RIVAL_PICKERS as readonly string[]).includes(arg ?? "")) errs.push(`${id}.${mode}: ${name} needs a rival picker`);
        else if (d.arg !== "none" && d.arg !== "rival" && !wordsOf(d.arg).includes(arg ?? "")) errs.push(`${id}.${mode}: ${name} needs one of ${wordsOf(d.arg).join("/")}`);
      }
    }
  }
  if (!f.tiers[f.caster.tier]) errs.push(`caster: unknown tier ${f.caster.tier}`);
  return errs;
}

export function loadPersonas(path: string): PersonasFile {
  const f = PersonasFile.parse(parse(readFileSync(path, "utf8")));
  const errs = checkTendencies(f);
  if (errs.length) throw new Error(`personas.yaml: ${errs.join("; ")}`);
  return f;
}

export interface SeatProfile {
  seat: string;
  personaId: string;
  persona: Persona;
  copy: number;
  tierName: string;
  tier: Tier;
  /** 0..1: how often the seat plays a persona flavour pick over the solid default (scripted) / how bold (LLM). */
  flair: number;
  variantLine?: string;
}

/** FNV-1a 32-bit, for seeding per-seat dials deterministically. */
export function fnv1a(s: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h >>> 0;
}

export function parseSeat(seat: string): { personaId: string; copy: number } | undefined {
  const m = /^house-([a-z][a-z0-9_]*?)(?:-(\d+))?$/.exec(seat);
  if (!m || !m[1]) return undefined;
  return { personaId: m[1], copy: m[2] ? Number(m[2]) : 1 };
}

export function seatProfile(f: PersonasFile, seat: string): SeatProfile | undefined {
  const s = parseSeat(seat);
  if (!s) return undefined;
  const persona = f.personas[s.personaId];
  if (!persona) return undefined;
  const v = f.variants[String(s.copy)];
  const tier = f.tiers[persona.tier];
  if (!tier) return undefined;
  // the dial (W5-02): the persona's flair + the copy variant's offset ± 0.1, seeded by the seat id
  const base = persona.flair + (v?.flair_offset ?? 0);
  const jitter = ((fnv1a(seat) % 2001) / 1000 - 1) * 0.1;
  const flair = Math.min(1, Math.max(0, base + jitter));
  return { seat, personaId: s.personaId, persona, copy: s.copy, tierName: persona.tier, tier, flair, ...(v ? { variantLine: v.line } : {}) };
}
