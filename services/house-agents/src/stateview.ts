// StateView (gateway schema/stateview.json, player + caster views). Parsed leniently: unknown fields pass through and
// missing optional ones default, because the gateway may add fields (it is additive) and the runner must never crash
// on a view. Every string in a view is untrusted data (rival radio, names, thoughts): it is quoted, never obeyed.
import { z } from "zod";

const Num = z.number().nullable().optional();

export const Legal = z.object({ name: z.string(), arg_kind: z.string() });

export const Rival = z.looseObject({
  id: z.string(),
  name: z.string().optional(),
  kind: z.string().optional(),
  alive: z.boolean().optional(),
  out: z.boolean().optional(),
  qualified: z.boolean().optional(),
  is_you: z.boolean().optional(),
  rank: z.number().nullable().optional(),
  score: z.number().nullable().optional(),
  height_m: Num,
  distance_m: Num,
  intent_seen: z.string().nullable().optional(),
});

export const You = z.looseObject({
  id: z.string(),
  name: z.string().optional(),
  kind: z.string().optional(),
  slot: z.number().optional(),
  alive: z.boolean().optional(),
  qualified: z.boolean().optional(),
  intent: z.string().nullable().optional(),
  height_m: Num,
  checkpoint: z.number().nullable().optional(),
  falls: z.number().optional(),
  hits: z.number().optional(),
  stars: z.number().optional(),
});

export const PlayerView = z.looseObject({
  view: z.literal("player"),
  status: z.string(),
  phase: z.string(),
  round: z.number().optional(),
  round_name: z.string().optional(),
  mode: z.string().optional(),
  beat: z.number(),
  moves: z.number().optional(),
  deadline_s: z.number().nullable().optional(),
  applied_to_beat: z.number().nullable().optional(),
  you: You,
  rivals: z.array(Rival).default([]),
  round_facts: z.record(z.string(), z.unknown()).nullable().optional(),
  events: z.array(z.string()).default([]),
  radio: z.array(z.looseObject({ from: z.string(), text: z.string() })).default([]),
  legal_intents: z.array(Legal).default([]),
  result: z.looseObject({ champion: z.boolean().optional(), rounds_survived: z.number().optional(), place: z.number().nullable().optional() }).optional(),
  onchain: z.unknown().optional(),
  error: z.string().nullable().optional(),
});
export type PlayerView = z.infer<typeof PlayerView>;
export type Rival = z.infer<typeof Rival>;

export const CasterView = z.looseObject({
  view: z.literal("caster"),
  status: z.string(),
  phase: z.string(),
  round: z.number().optional(),
  round_name: z.string().optional(),
  mode: z.string().optional(),
  beat: z.number().optional(),
  agents: z
    .array(
      z.looseObject({
        id: z.string(),
        name: z.string().optional(),
        kind: z.string().optional(),
        alive: z.boolean().optional(),
        out: z.boolean().optional(),
        rank: z.number().nullable().optional(),
        score: z.number().nullable().optional(),
        current_intent: z.string().nullable().optional(),
        last_thought: z.string().nullable().optional(),
      }),
    )
    .default([]),
  highlights: z.array(z.looseObject({ id: z.string(), type: z.string().optional(), actors: z.array(z.string()).default([]), drama: z.number().optional(), beat: z.number().optional() })).default([]),
  odds: z.record(z.string(), z.number()).default({}),
  events: z.array(z.string()).default([]),
  caster: z.looseObject({ score: z.number().optional(), open_predictions: z.array(z.unknown()).default([]) }).optional(),
  legal_actions: z.array(z.string()).default([]),
  onchain: z.unknown().optional(),
  result: z.unknown().optional(),
  error: z.string().nullable().optional(),
});
export type CasterView = z.infer<typeof CasterView>;

/** Alive rival ids other than me (the valid targets of a rival intent). */
export function aliveRivals(v: PlayerView): Rival[] {
  return v.rivals.filter((r) => !r.is_you && r.id !== v.you.id && r.alive !== false && r.out !== true);
}
