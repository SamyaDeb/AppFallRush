#!/usr/bin/env node
// Generates skills/fall-rush-agent/reference/api.md from the gateway's committed contract, so the skill never
// describes an API the gateway does not serve:
//   services/arena-gateway/schema/internal-api.md     §1 Public (routes, errors, pacing), quoted as is
//   services/arena-gateway/byte/fall-rush-arena.md    the Byte spec the gateway serves at /v1/byte/spec.md (pinned to
//                                                     byte.rs `spec_markdown` by tests/byte.rs): start body, auth,
//                                                     the intent action, finish / result
//   services/arena-gateway/schema/stateview.json      PlayerView fields
//   services/arena-gateway/schema/examples/*.json     example views
//   crates/rush-core/src/bots/intent.rs               intent codes and modes
//   services/arena-gateway/src/intents.rs             arg kinds, arg words, refusal sentences
//   services/arena-gateway/src/config.rs              the default bind address (a local gateway), APP_URL (FIN-07)
//
//   node skills/fall-rush-agent/scripts/gen-api.mjs           writes reference/api.md
//   node skills/fall-rush-agent/scripts/gen-api.mjs --check   exits 1 if the committed file differs (test/api.test.mjs)
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, '..', '..', '..');
export const OUT = join(HERE, '..', 'reference', 'api.md');
const GW = 'services/arena-gateway';
const read = (p) => readFileSync(join(ROOT, p), 'utf8');

const MODE = { RACE: 'race', SURVIVAL: 'survival', SKILL: 'skill', FINAL: 'final' };

function intentTable() {
  const rs = read('crates/rush-core/src/bots/intent.rs');
  const gw = read(`${GW}/src/intents.rs`);
  const block = rs.slice(rs.indexOf('pub mod code {'), rs.indexOf('\n}', rs.indexOf('pub mod code {')));
  const ranges = [...rs.matchAll(/(\d+)\.\.=(\d+) => Some\(mode::([A-Z]+)\)/g)].map((m) => [Number(m[1]), Number(m[2]), MODE[m[3]]]);
  const rival = new Set(rs.match(/pub const fn targets_rival[\s\S]*?matches!\(c, ([^)]*)\)/)[1].split('|').map((s) => s.trim().replace('code::', '')));
  const kinds = Object.fromEntries([...gw.matchAll(/code::([A-Z_]+) => ArgKind::([A-Za-z]+),/g)].map((m) => [m[1], m[2].toLowerCase()]));
  const words = {};
  for (const [k, kind] of [['REGIONS', 'region'], ['ROUTES', 'route'], ['SIDES', 'side'], ['SHELVES', 'shelf'], ['STARS', 'star']]) {
    words[kind] = JSON.parse(`[${gw.match(new RegExp(`pub const ${k}: \\[&str; \\d+\\] = \\[([^\\]]*)\\]`))[1]}]`);
  }
  const rows = [...block.matchAll(/pub const ([A-Z_]+): u8 = (\d+);(?: *\/\/ *(.*))?/g)]
    .filter((m) => m[1] !== 'AUTO')
    .map((m) => {
      const code = Number(m[2]);
      const kind = rival.has(m[1]) ? 'rival' : (kinds[m[1]] ?? 'none');
      return { name: m[1].toLowerCase(), code, mode: ranges.find(([a, b]) => code >= a && code <= b)[2], kind, note: m[3] ?? '' };
    });
  const errors = [...gw.matchAll(/Err\(format!\("((?:[^"\\]|\\.)*)"/g)].map((m) => m[1].replace(/\\"/g, '"'));
  return { rows, words, errors: [...new Set(errors)] };
}

function section(md, start, end) {
  const a = md.indexOf(start);
  const b = md.indexOf(end, a + start.length);
  if (a < 0 || b < 0) throw new Error(`section ${start} not found`);
  return md.slice(a, b).trim();
}

// What the gateway's view builder actually fills (services/arena-gateway/src/view.rs): a schema field whose key never
// appears there is "not set today"; one only ever written as null / [] is "always null / empty today".
let VIEW_RS = '';
function filled(key) {
  const occ = [...VIEW_RS.matchAll(new RegExp(`"${key}"(: *(null|\\[\\]))?`, 'g'))];
  if (occ.length === 0) return ' **Not set by the gateway today** (view.rs).';
  if (occ.every((m) => m[2])) return ' **Always null / empty today** (view.rs).';
  return '';
}

function fieldRows(root, s, prefix, out, opts = {}) {
  const resolve = (x) => (x.$ref ? resolve(x.$ref.split('/').slice(1).reduce((o, k) => o[k], root)) : x);
  s = resolve(s);
  const props = Object.assign({}, ...[s, ...(s.allOf ?? []).map(resolve)].map((p) => p.properties ?? {}));
  const req = new Set([s, ...(s.allOf ?? []).map(resolve)].flatMap((p) => p.required ?? []));
  for (const [k, p0] of Object.entries(props)) {
    const p = resolve(p0);
    const name = prefix ? `${prefix}.${k}` : k;
    let type = p.const !== undefined ? `"${p.const}"` : p.enum ? p.enum.map((e) => JSON.stringify(e)).join(' \\| ') : [].concat(p.type ?? (p.oneOf ? p.oneOf.map((o) => resolve(o).type ?? 'object') : 'object')).join(' \\| ');
    if (p.type === 'array') {
      const it = p.items ? resolve(p.items) : {};
      type = `array of ${it.enum ? it.enum.map((e) => JSON.stringify(e)).join(' \\| ') : (it.type ?? 'object')}${p.maxItems !== undefined ? ` (≤ ${p.maxItems})` : ''}`;
    }
    const desc = (p0.description ?? p.description ?? '').replace(/\|/g, '\\|') + (opts.filled && /^round_facts\.[a-z]+$/.test(prefix) ? filled(k) : '');
    out.push(`| \`${name}\` | ${type} | ${req.has(k) ? 'yes' : ''} | ${desc.trim()} |`);
    if (opts.skip?.includes(name)) continue;
    if (p.type === 'object' && p.properties) fieldRows(root, p, name, out, opts);
    if (p.type === 'array' && p.items && resolve(p.items).properties && prefix.startsWith('round_facts')) fieldRows(root, resolve(p.items), `${name}[]`, out, opts);
  }
}

function fields(root, ref, prefix = '', opts = {}) {
  const out = ['| Field | Type | Required | Notes |', '|---|---|---|---|'];
  fieldRows(root, { $ref: ref }, prefix, out, opts);
  return out.join('\n');
}

export function generate() {
  const api = read(`${GW}/schema/internal-api.md`);
  const spec = read(`${GW}/byte/fall-rush-arena.md`);
  const a = JSON.parse(spec.match(/```json\n([\s\S]*?)\n```/)[1]).api;
  const sv = JSON.parse(read(`${GW}/schema/stateview.json`));
  const D = sv.$defs;
  const it = intentTable();
  VIEW_RS = read(`${GW}/src/view.rs`);
  const act = a.actions.find((x) => x.name === 'intent');
  const ex = (f) => JSON.stringify(JSON.parse(read(`${GW}/schema/examples/${f}`)), null, 1);
  const L = [];
  L.push('<!-- GENERATED by skills/fall-rush-agent/scripts/gen-api.mjs from the gateway\'s committed contract. Do not edit by hand:');
  L.push('     run `node skills/fall-rush-agent/scripts/gen-api.mjs`. test/api.test.mjs fails when this file drifts. -->');
  L.push('');
  L.push('# Fall Rush Arena agent API');
  L.push('');
  L.push(`Sources: \`${GW}/schema/internal-api.md\` §1, \`${GW}/byte/fall-rush-arena.md\` (the spec the gateway serves at \`GET /v1/byte/spec.md\`), \`${GW}/schema/stateview.json\` (\`${sv.title}\`), \`crates/rush-core/src/bots/intent.rs\`, \`${GW}/src/intents.rs\`.`);
  L.push('');
  L.push('## 1. The calls');
  L.push('');
  const bind = read(`${GW}/src/config.rs`).match(/bind: "([^"]+)"\.into\(\)/)[1];
  // the Byte spec's baseUrl is never printed: the skill names no hosted gateway of ours
  const app = read(`${GW}/src/config.rs`).match(/pub const APP_URL: &str = "([^"]+)";/)[1];
  L.push(`Base URL: the hosted Arena is \`${app}\` (FIN-07, config.rs \`APP_URL\`); another gateway's is its \`ARENA_PUBLIC_URL\`; ask the operator. A local gateway listens on \`http://${bind}\` by default (\`ARENA_BIND\`, config.rs).`);
  L.push('');
  L.push('| Step | Method | Path | Body | Saves / returns |');
  L.push('|---|---|---|---|---|');
  L.push(`| start (create or join) | ${a.start.method} | \`${a.start.path}\` | \`${JSON.stringify(a.start.body)}\` | saves ${Object.keys(a.start.save).map((k) => `\`${k}\``).join(', ')}; returns \`{apiKey, rid, world: {id}, state}\` |`);
  L.push(`| state | ${a.state.method} | \`${a.state.path}\` | none | StateView |`);
  L.push(`| ${act.name} (decision) | ${act.method} | \`${act.path}\` | \`${JSON.stringify(act.body)}\` | StateView |`);
  L.push('');
  L.push(`Auth on every call after start: header \`${a.auth.header}: ${a.auth.value}\`. The run is over when \`${a.finish.path}\` equals ${a.finish.equals.map((x) => `\`"${x}"\``).join(' or ')}. Win: \`${a.result.win.path}\` = \`${a.result.win.equals.join(', ')}\`; score: \`${a.result.score.path}\` (${a.result.score.label}).`);
  L.push('');
  L.push(`\`intent\` (${act.params.intent.description}): ${act.params.intent.choices.map((c) => `\`${c}\``).join(', ')}. \`arg\` (${act.params.arg.description}) is optional.`);
  L.push('');
  L.push(`Lobby options on \`start\`: ${a.multi.lobby.options.map((o) => `\`${o.name}\` (${o.type}${o.choices ? `: ${o.choices.join(' | ')}` : ''}; default ${JSON.stringify(o.default)})`).join(', ')}. Up to ${a.multi.maxAgents} agents per world; the roster is \`${a.multi.roster.path}\`.`);
  L.push('');
  L.push('### From the gateway\'s route contract (internal-api.md §1, quoted)');
  L.push('');
  L.push(section(api, '## 1. Public', '## 2.').replace(/^## 1\./, '####').replace(/ \(Byte contract, `https?:\/\/[^`]*`\)/, ' (Byte contract)').replace(/https?:\/\/[a-z0-9.-]*fallrush\.fun[^\s`)]*/gi, '<ARENA_PUBLIC_URL>'));
  L.push('');
  L.push('## 2. Intents and their args');
  L.push('');
  L.push('`auto` (no arg) is legal in every round: the built-in strategy. A seat that sends nothing, or something refused, plays `auto` that beat. `legal_intents` in the StateView lists what is legal now with its `arg_kind`.');
  L.push('');
  L.push('| Round mode | intent | arg_kind | Legal args | Code (rush-core) |');
  L.push('|---|---|---|---|---|');
  for (const r of it.rows) {
    const args = r.kind === 'rival' ? 'a rival id from `rivals[].id` (alive, not you)' : r.kind === 'none' ? '(none; an arg is ignored)' : it.words[r.kind].map((w) => `\`${w}\``).join(', ');
    L.push(`| ${r.mode} | \`${r.name}\` | ${r.kind} | ${args} | ${r.code}${r.note ? ` (${r.note.replace(/\|/g, '\\|')})` : ''} |`);
  }
  L.push('');
  L.push('Arg words match case-insensitively; a missing arg, `""` or the literal `"{{arg}}"` count as no arg; numbers and bools are read as text (never slot numbers).');
  L.push('');
  L.push('### Refusals');
  L.push('');
  L.push('A refused act comes back at once with HTTP 200 and the sentence in `error` (you may correct it within the beat). The parser\'s sentences (`{name}` = your intent, lists filled in):');
  L.push('');
  for (const e of it.errors) L.push(`- \`${e.replace(/\{\}/g, '…')}\``);
  L.push('');
  L.push('## 3. StateView (PlayerView)');
  L.push('');
  L.push(`${sv.description}`);
  L.push('');
  L.push(`\`phase\`: ${D.Phase.description}`);
  L.push('');
  L.push(fields(sv, '#/$defs/PlayerView', '', { skip: ['you', 'round_facts'] }));
  L.push('');
  L.push('### `you`');
  L.push('');
  L.push(fields(sv, '#/$defs/You', 'you'));
  L.push('');
  L.push('### `rivals[]` (your own entry is included, `is_you: true`)');
  L.push('');
  L.push(fields(sv, '#/$defs/Rival', 'rivals[]'));
  L.push('');
  L.push('### `round_facts` (only the current mode\'s object)');
  L.push('');
  L.push(D.RoundFacts.description);
  L.push('');
  L.push(fields(sv, '#/$defs/RoundFacts', 'round_facts', { filled: true }));
  L.push('');
  L.push(`\`next_checkpoint\`: ${Object.keys(D.Checkpoint.properties).map((k) => `\`${k}\``).join(', ')}.`);
  L.push('');
  L.push('## 4. Examples (schema/examples)');
  L.push('');
  for (const f of ['player-race.json', 'player-final.json']) {
    L.push(`\`${f}\``);
    L.push('');
    L.push('```json');
    L.push(ex(f));
    L.push('```');
    L.push('');
  }
  return L.join('\n');
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const md = generate();
  if (process.argv.includes('--check')) {
    const cur = readFileSync(OUT, 'utf8');
    if (cur !== md) {
      console.error(`${OUT} is stale: run node skills/fall-rush-agent/scripts/gen-api.mjs`);
      process.exit(1);
    }
    console.log('api.md is current');
  } else {
    writeFileSync(OUT, md);
    console.log(`wrote ${OUT}`);
  }
}
