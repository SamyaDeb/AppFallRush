export const name = 'fresh-agent';
const legal = (v, n) => v.legal_intents.some((l) => l.name === n);
const pick = (v, ...c) => { for (const [i, a] of c) if (legal(v, i) && a !== undefined) return a === null ? { intent: i } : { intent: i, arg: a }; return { intent: 'auto' }; };
export default function decide(v) {
  if (v.error) return { intent: 'auto' };
  const f = v.round_facts?.[v.mode] ?? {};
  const me = v.rivals.find((r) => r.is_you);
  const others = v.rivals.filter((r) => !r.is_you && r.alive);
  switch (v.mode) {
    case 'race': {
      const behind = me && me.rank > Math.ceil((others.length + 1) * 2 / 3);
      return behind ? pick(v, ['all_in', null], ['take_route', 'safe']) : pick(v, ['take_route', 'safe']);
    }
    case 'survival': {
      const r = f.goo?.reaches_you_in_s;
      if (r !== undefined && r < 8) return pick(v, ['rush_checkpoint', null]);
      return pick(v, ['spiral', 'left'], ['steady_climb', null]);
    }
    case 'skill': {
      const rich = others.filter((r) => r.score >= 2).sort((a, b) => b.score - a.score)[0];
      return pick(v, ['rob', rich?.id], ['hunt_star', 'golden'], ['auto', null]);
    }
    case 'final': return pick(v, ['hold_ground', null]);
    default: return { intent: 'auto' };
  }
}
