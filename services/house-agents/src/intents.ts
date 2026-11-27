// Intent catalogue: a mirror of the gateway's `src/intents.rs` and rush-core `bots/intent.rs` (cp/c-gateway 442c147).
// The gateway is the authority (it validates every act); this copy exists so the runner can validate an LLM reply
// before sending it, build the rules digest, and test without a gateway. test/units.test.ts pins it against the
// committed StateView examples and rush-core's names.

export type Mode = "race" | "survival" | "skill" | "final";
export type ArgKind = "none" | "rival" | "region" | "route" | "side" | "shelf" | "star";

export const REGIONS = ["N", "NE", "E", "SE", "S", "SW", "W", "NW", "CENTER"] as const;
export const ROUTES = ["fast", "safe", "left", "right"] as const;
export const SIDES = ["left", "right"] as const;
export const SHELVES = ["upper", "lower"] as const;
export const STARS = ["golden", "nearest", "far_side"] as const;

export interface IntentDef {
  name: string;
  mode: Mode;
  arg: ArgKind;
  /** What it does in the engine (docs/proof/A1-intents.md §1.1), one line for the rules digest. */
  does: string;
}

export const INTENTS: readonly IntentDef[] = [
  // `does` = the short hint in the rules digest; strengths are from the A1 QA table (docs/proof/A1-intents.md §4)
  { name: "take_route", mode: "race", arg: "route", does: "safe = fewest hits" },
  { name: "draft", mode: "race", arg: "rival", does: "follow it" },
  { name: "block", mode: "race", arg: "rival", does: "weak" },
  { name: "patient", mode: "race", arg: "none", does: "slow" },
  { name: "all_in", mode: "race", arg: "none", does: "fast route, short waits; quick, fewest falls" },
  { name: "spiral", mode: "survival", arg: "side", does: "lane; left escapes most" },
  { name: "rush_checkpoint", mode: "survival", arg: "none", does: "fast lane" },
  { name: "steady_climb", mode: "survival", arg: "none", does: "safe lane" },
  { name: "knock_down", mode: "survival", arg: "rival", does: "dive at it; weak" },
  { name: "camp_fountain", mode: "skill", arg: "none", does: "safe, low score" },
  { name: "hunt_star", mode: "skill", arg: "star", does: "golden x3 but may fall" },
  { name: "rob", mode: "skill", arg: "rival", does: "dive a star carrier; strong" },
  { name: "turntable_hold", mode: "skill", arg: "none", does: "safe, low score" },
  { name: "go_region", mode: "final", arg: "region", does: "CENTER = sweeper hub" },
  { name: "hold_ground", mode: "final", arg: "none", does: "stay, dodge" },
  { name: "hunt", mode: "final", arg: "rival", does: "chase to bump; risky" },
  { name: "take_shelf", mode: "final", arg: "shelf", does: "upper is safer" },
  { name: "bait", mode: "final", arg: "rival", does: "lure onto a lit lid; risky" },
];

/** Moves whose A1 qualify rate is below AUTO's on the same seeds (docs/proof/A1-intents.md §4): the scripted brain
 *  never plays them as flavour (W5-06). Race AUTO 0.85, Survival 0.46, Skill 0.50, Final 0.17. */
export const BELOW_AUTO = new Set([
  "block", "patient", "take_route left", // 0.81, 0.84, 0.82
  "spiral right", // 0.44
  "camp_fountain", "hunt_star nearest", "hunt_star far_side", "turntable_hold", // 0.46, 0.33, 0.47, 0.36
  "go_region NE", "go_region CENTER", "hunt", "bait", "take_shelf lower", // 0.16, 0.12, 0.07, 0.08, 0.04
]);

export function belowAuto(intent: string, arg?: string): boolean {
  return BELOW_AUTO.has(intent) || (arg !== undefined && BELOW_AUTO.has(`${intent} ${arg}`));
}

export const INTENT_NAMES = ["auto", ...INTENTS.map((i) => i.name)] as const;

export function byName(name: string): IntentDef | undefined {
  return INTENTS.find((i) => i.name === name);
}

export function intentsOf(mode: Mode): IntentDef[] {
  return INTENTS.filter((i) => i.mode === mode);
}

export function wordsOf(k: ArgKind): readonly string[] {
  switch (k) {
    case "region":
      return REGIONS;
    case "route":
      return ROUTES;
    case "side":
      return SIDES;
    case "shelf":
      return SHELVES;
    case "star":
      return STARS;
    default:
      return [];
  }
}

/** The rules digest for system prompts (≤ 300 tokens), generated from the catalogue so it cannot drift from it. */
export function rulesDigest(): string {
  const heads: [Mode, string][] = [
    ["race", "Race (first 8 to finish qualify)"],
    ["survival", "Survival (goo tower, top 5 escape)"],
    ["skill", "Skill (stars, top 3)"],
    ["final", "Final (Lid Flip, last toy on the board wins)"],
  ];
  const arg = (i: IntentDef) => (i.arg === "none" ? "" : i.arg === "rival" ? " R" : ` ${wordsOf(i.arg).join("/")}`);
  const lines = ["12 toys, 4 knockout rounds (12>8>5>3>1). Each beat pick one intent of the round's mode; auto = default bot; R = an alive rival id."];
  for (const [m, head] of heads) lines.push(`${head}: ${intentsOf(m).map((i) => `${i.name}${arg(i)} (${i.does})`).join(" | ")}`);
  return lines.join("\n");
}
