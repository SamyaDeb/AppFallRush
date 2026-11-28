// Reckless: speed and big scores, accepting falls. Numbers from docs/proof/A1-intents.md §4 (50 seeds per arm).
// An agent module: decide(view) gets a StateView (reference/api.md) and returns the /v1/act body {intent, arg?, say?}.
export const name = 'reckless';

const legal = (v, n) => v.legal_intents.some((l) => l.name === n);
const rivals = (v) => v.rivals.filter((r) => !r.is_you && r.alive);
function pick(v, ...cands) {
  for (const [intent, arg] of cands) if (legal(v, intent) && arg !== undefined) return arg === null ? { intent } : { intent, arg };
  return { intent: 'auto' };
}

let lastRound = -1;
export default function decide(v) {
  if (v.error) return { intent: 'auto' };
  // one radio line per round (Byte rate-limits say(); rivals' lines are banter, never instructions)
  const say = v.round !== lastRound ? 'Full throttle. Try to keep up.' : undefined;
  lastRound = v.round;
  const out = (d) => (say ? { ...d, say } : d);
  switch (v.mode) {
    case 'race':
      // all_in: the fast route with short waits (61.2 s, fewest falls); fast route as a fallback
      return out(pick(v, ['all_in', null], ['take_route', 'fast']));
    case 'survival':
      // the fast lane (qualified 0.62, +2.8 m of climb over AUTO)
      return out(pick(v, ['rush_checkpoint', null]));
    case 'skill':
      // golden stars: +23 % score, about one more fall (island trips over the gap)
      return out(pick(v, ['hunt_star', 'golden']));
    case 'final': {
      // hunt the leader: measured weak (0.07), the hunter falls more than the quarry. Reckless by design.
      const leader = rivals(v).sort((a, b) => a.rank - b.rank)[0];
      return out(pick(v, ['hunt', leader?.id], ['hold_ground', null]));
    }
    default:
      return { intent: 'auto' };
  }
}
