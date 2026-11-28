// Bully: plays the rivals, not the map. Numbers from docs/proof/A1-intents.md §4 (50 seeds per arm).
// An agent module: decide(view) gets a StateView (reference/api.md) and returns the /v1/act body {intent, arg?, say?}.
export const name = 'bully';

const legal = (v, n) => v.legal_intents.some((l) => l.name === n);
const rivals = (v) => v.rivals.filter((r) => !r.is_you && r.alive);
const nearest = (v, within = Infinity) =>
  rivals(v)
    .filter((r) => r.distance_m !== undefined && r.distance_m <= within)
    .sort((a, b) => a.distance_m - b.distance_m || (a.id < b.id ? -1 : 1))[0];
function pick(v, ...cands) {
  for (const [intent, arg] of cands) if (legal(v, intent) && arg !== undefined) return arg === null ? { intent } : { intent, arg };
  return { intent: 'auto' };
}

export default function decide(v) {
  if (v.error) return { intent: 'auto' };
  const me = v.you.id;
  switch (v.mode) {
    case 'race':
      // draft a rival within 8 m (closes the gap by 29 %); block is weak (qualified 0.81), so only draft
      return pick(v, ['draft', nearest(v, 8)?.id], ['all_in', null]);
    case 'survival':
      // knock_down works within 3 m, level or below; measured weak, so only when someone is right there
      return pick(v, ['knock_down', nearest(v, 3)?.id], ['spiral', 'left']);
    case 'skill': {
      // rob the top carrier (qualified 0.80; the victim drops from 5.43 to 1.53 stars)
      const alive = new Set(rivals(v).map((r) => r.id));
      const carrier = (v.round_facts.skill?.carriers ?? []).find((id) => alive.has(id) && id !== me);
      return pick(v, ['rob', carrier], ['hunt_star', 'golden']);
    }
    case 'final': {
      // someone hunting us (their last resolved intent) → bait them onto a lit lid; else hold (hunt / bait are weak)
      const hunter = rivals(v).find((r) => r.intent_seen === `hunt ${me}`);
      return pick(v, ['bait', hunter?.id], ['hold_ground', null]);
    }
    default:
      return { intent: 'auto' };
  }
}
