#!/usr/bin/env node
// Plays your agent module in N local matches against house bots and prints how it did.
//
//   node skills/fall-rush-agent/harness/run-agent.mjs <agent.mjs> [--matches 20] [--seed 1] [--slot N]
//        [--opponents mixed|solid|auto|<module.mjs>] [--rounds full|final_only] [--full] [--json] [--show-refusals]
//
// An agent module exports `decide(view)` (default or named; sync or async): it gets a StateView (the same shape the
// gateway's POST /v1/act returns) and returns the body you would POST: {intent, arg?, say?}. Matches are deterministic
// per seed. Your seat moves around the table (slot = match index mod 12, mod 3 in final_only) unless --slot is given.
// By default a match stops once your agent is out (its result is known); --full plays every match to the end.
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { loadEngine, LocalMatch, loadAgent } from './local-sim.mjs';
import { houseSeats } from './house-bots.mjs';

const ROUND = ['out in Race', 'out in Survival', 'out in Skill', 'out in the Final', 'champion'];

/** Runs `matches` local matches of `decide` and returns the stats (also used by the tests). */
export async function runAgent(decide, { matches = 20, seed = 1, slot = null, opponents = 'mixed', rounds = 'full', full = false, name = 'you' } = {}) {
  const e = await loadEngine();
  let opp = null;
  if (!['mixed', 'solid', 'auto'].includes(opponents)) opp = await loadAgent(resolve(opponents));
  const res = { matches, rounds, opponents, wins: 0, roundsSurvived: [0, 0, 0, 0, 0], decisions: 0, illegal: 0, refusedDecisions: 0, auto: 0, late: 0, errors: 0, byMode: {}, refusals: [], beats: 0 };
  for (let i = 0; i < matches; i++) {
    const s = slot ?? (rounds === 'final_only' ? i % 3 : i % 12);
    const seats = houseSeats(opp ? 'auto' : opponents);
    if (opp) for (let k = 0; k < 12; k++) seats[k] = { ...seats[k], decide: opp.decide, name: `${seats[k].id} (${opponents})` };
    seats[s] = { id: `agent-${name}`.slice(0, 24), name, kind: 'BYTE', decide };
    const m = new LocalMatch(e, { seats, seed: `${seed}:${i}`, rounds, stopWhenOut: full ? null : [s] });
    const sum = await m.play();
    const me = sum.seats[s];
    res.beats += sum.beats;
    if (me.champion) res.wins++;
    res.roundsSurvived[me.rounds_survived]++;
    for (const k of ['decisions', 'illegal', 'refusedDecisions', 'auto', 'late', 'errors']) res[k] += me[k];
    for (const [mode, x] of Object.entries(me.byMode)) {
      const t = (res.byMode[mode] ??= { decisions: 0, illegal: 0, auto: 0 });
      for (const k of Object.keys(t)) t[k] += x[k];
    }
    for (const r of me.refusals) if (res.refusals.length < 50) res.refusals.push({ match: i, ...r });
    m.free();
  }
  res.winRate = res.wins / matches;
  res.meanRoundsSurvived = res.roundsSurvived.reduce((a, n, k) => a + n * k, 0) / matches;
  res.refusedRate = res.decisions ? res.refusedDecisions / res.decisions : 0; // share of decisions with ≥ 1 refusal
  res.autoRate = res.decisions ? res.auto / res.decisions : 0;
  return res;
}

function pct(x) {
  return `${(100 * x).toFixed(1)}%`;
}

export function report(r, file) {
  const L = [];
  L.push(`${file}: ${r.matches} local matches (${r.rounds}, opponents ${r.opponents})`);
  L.push(`  win rate              ${pct(r.winRate)} (${r.wins}/${r.matches})`);
  L.push(`  mean rounds survived  ${r.meanRoundsSurvived.toFixed(2)} of 4`);
  L.push(`  finishes              ${r.roundsSurvived.map((n, k) => `${ROUND[k]} ${n}`).join(' · ')}`);
  L.push(`  decisions             ${r.decisions} (${(r.decisions / r.matches).toFixed(1)} per match; live, one /v1/act call each plus one per correction)`);
  L.push(`  illegal intents       ${r.illegal} refused acts, in ${r.refusedDecisions} decisions (${pct(r.refusedRate)} of decisions)`);
  L.push(`  played AUTO           ${r.auto} (${pct(r.autoRate)}: chose auto, refused twice, too slow or threw)`);
  if (r.late || r.errors) L.push(`  late / threw          ${r.late} / ${r.errors}`);
  for (const [mode, x] of Object.entries(r.byMode)) L.push(`  ${mode.padEnd(9)}             ${x.decisions} decisions, ${x.illegal} illegal, ${x.auto} auto`);
  return L.join('\n');
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const argv = process.argv.slice(2);
  const opt = (k, d) => {
    const i = argv.indexOf(`--${k}`);
    return i >= 0 ? argv[i + 1] : d;
  };
  const VALUED = new Set(['--matches', '--seed', '--slot', '--opponents', '--rounds']);
  const file = argv.find((a, i) => !a.startsWith('--') && !VALUED.has(argv[i - 1]));
  if (!file) {
    console.error('usage: node run-agent.mjs <agent.mjs> [--matches 20] [--seed 1] [--slot N] [--opponents mixed|solid|auto|<module.mjs>] [--rounds full|final_only] [--full] [--json] [--show-refusals]');
    process.exit(2);
  }
  const agent = await loadAgent(resolve(file));
  const r = await runAgent(agent.decide, {
    matches: Number(opt('matches', 20)),
    seed: opt('seed', '1'),
    slot: opt('slot') === undefined ? null : Number(opt('slot')),
    opponents: opt('opponents', 'mixed'),
    rounds: opt('rounds', 'full'),
    full: argv.includes('--full'),
    name: agent.name ?? file.replace(/^.*\//, '').replace(/\.m?js$/, ''),
  });
  if (argv.includes('--json')) console.log(JSON.stringify(r, null, 1));
  else {
    console.log(report(r, file));
    if (argv.includes('--show-refusals') || r.illegal > 0) {
      const shown = r.refusals.slice(0, argv.includes('--show-refusals') ? 50 : 5);
      if (shown.length) console.log(`  refusals (first ${shown.length}):\n${shown.map((x) => `    match ${x.match} beat ${x.beat} ${x.mode}: ${x.intent ?? ''} ${x.arg ?? ''} -> ${x.error}`).join('\n')}`);
    }
  }
}
