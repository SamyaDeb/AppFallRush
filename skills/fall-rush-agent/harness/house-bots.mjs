// House-bot opponents for the local harness: deterministic heuristics, no LLM, so local runs are free and repeatable.
//
// `solid` is the house agents' scripted default (services/house-agents/src/brain/scripted.ts `solidDefault`, W5-05),
// whose picks come from the A1 QA table (docs/proof/A1-intents.md §4, 50 seeds per arm):
//   race all_in · survival spiral left · skill rob <top carrier> else hunt_star golden ·
//   final take_shelf upper when on the lower shelf, else hold_ground
// `auto` sends "auto" every beat (rush-core's built-in strategy, what a silent or invalid seat plays).

function aliveRivals(v) {
  return v.rivals.filter((r) => !r.is_you && r.alive);
}

function legalHas(v, name) {
  return v.legal_intents.some((l) => l.name === name);
}

export function solid(v) {
  const pick = (cands) => {
    for (const [intent, arg] of cands) if (legalHas(v, intent) && arg !== undefined) return arg === null ? { intent } : { intent, arg };
    return { intent: 'auto' };
  };
  switch (v.mode) {
    case 'race':
      return pick([['all_in', null], ['take_route', 'fast']]);
    case 'survival':
      return pick([['spiral', 'left'], ['rush_checkpoint', null]]);
    case 'skill': {
      const alive = new Set(aliveRivals(v).map((r) => r.id));
      const carrier = (v.round_facts.skill?.carriers ?? []).find((id) => alive.has(id));
      return pick([['rob', carrier], ['hunt_star', 'golden']]);
    }
    case 'final':
      return pick(v.round_facts.final?.your_shelf === 'lower' ? [['take_shelf', 'upper'], ['hold_ground', null]] : [['hold_ground', null]]);
    default:
      return { intent: 'auto' };
  }
}

export function auto() {
  return { intent: 'auto' };
}

export const POLICIES = { solid, auto };

const NAMES = ['Bolt', 'Prof', 'Jinx', 'Moss', 'Rook', 'Pip', 'Vex', 'Dot', 'Gale', 'Nib', 'Oz', 'Tam'];

/**
 * Twelve seats of house bots: `mixed` alternates solid and auto, `solid` / `auto` use one policy. The seat ids look
 * like the gateway's house seats (`house-bolt`).
 */
export function houseSeats(kind = 'mixed') {
  return NAMES.map((n, s) => {
    const p = kind === 'mixed' ? (s % 2 === 0 ? 'solid' : 'auto') : kind;
    const decide = POLICIES[p];
    if (!decide) throw new Error(`unknown opponents "${kind}" (mixed, solid, auto)`);
    return { id: `house-${n.toLowerCase()}`, name: `${n} (${p})`, kind: 'HOUSE', decide, policy: p };
  });
}
