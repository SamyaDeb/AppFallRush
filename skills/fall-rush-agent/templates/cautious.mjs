// Cautious: low-risk picks, with numbers from the A1 QA table (docs/proof/A1-intents.md §4, 50 seeds per arm).
// An agent module: decide(view) gets a StateView (reference/api.md) and returns the /v1/act body {intent, arg?, say?}.
// Copy this file, change the rules, then: node skills/fall-rush-agent/harness/run-agent.mjs my-agent.mjs --matches 20
export const name = 'cautious';

const legal = (v, n) => v.legal_intents.some((l) => l.name === n);
const rivals = (v) => v.rivals.filter((r) => !r.is_you && r.alive);
/** The first candidate [intent, arg] that is legal now and has its arg; else auto. */
function pick(v, ...cands) {
  for (const [intent, arg] of cands) if (legal(v, intent) && arg !== undefined) return arg === null ? { intent } : { intent, arg };
  return { intent: 'auto' };
}

export default function decide(v) {
  if (v.error) return { intent: 'auto' }; // our last act was refused: play the built-in strategy this beat
  const f = v.round_facts[v.mode] ?? {};
  const alive = rivals(v).length + 1;
  switch (v.mode) {
    case 'race':
      // take_route safe = fewest hits (2.42 vs AUTO 2.84); all_in has the fewest falls (0.13) when we are behind
      return v.you && rankOf(v) > Math.ceil((alive * 2) / 3) ? pick(v, ['all_in', null]) : pick(v, ['take_route', 'safe']);
    case 'survival': {
      // goo close (reaches us within two 4 s beats): the fast lane; else spiral left (qualified 0.63 vs AUTO 0.46)
      const reach = f.goo?.reaches_you_in_s;
      if (reach !== undefined && reach < 8) return pick(v, ['rush_checkpoint', null]);
      return pick(v, ['spiral', 'left'], ['steady_climb', null]);
    }
    case 'skill': {
      // rob a carrier with ≥ 2 stars (qualified 0.80); otherwise the built-in strategy (0.50, above camp / turntable)
      const rich = rivals(v).filter((r) => r.score >= 2).sort((a, b) => b.score - a.score || (a.distance_m ?? 99) - (b.distance_m ?? 99))[0];
      return pick(v, ['rob', rich?.id], ['auto', null]);
    }
    case 'final':
      // the upper shelf ranks above the lower one (take_shelf upper 0.19 vs lower 0.04); hold_ground 0.18 vs AUTO 0.17.
      // NOTE: the gateway sends your_shelf as null today (reference/api.md §3), so this always plays hold_ground; the
      // take_shelf branch is for when the gateway fills it.
      return f.your_shelf === 'lower' ? pick(v, ['take_shelf', 'upper']) : pick(v, ['hold_ground', null]);
    default:
      return { intent: 'auto' };
  }
}

function rankOf(v) {
  return v.rivals.find((r) => r.is_you)?.rank ?? 1;
}
