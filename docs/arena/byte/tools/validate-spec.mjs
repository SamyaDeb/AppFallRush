#!/usr/bin/env node
// Validates the Byte spec documents we upload against Byte's public spec (fetched copy:
// docs/arena/byte/fetched/2026-11-28-game-spec.md, "GS" below) and against the gateway's generator.
//
//   node docs/arena/byte/tools/validate-spec.mjs            check docs/arena/byte/*.md (exit 1 on any problem)
//   node docs/arena/byte/tools/validate-spec.mjs --sync     copy the generated files from services/arena-gateway/byte/
//                                                           (regenerate those first: ARENA_WRITE_SPEC=1 cargo test
//                                                           --test byte committed_spec_documents_match_the_generator)
//   node docs/arena/byte/tools/validate-spec.mjs --live https://app.fallrush.fun
//                                                           also: the live gateway's api block equals ours, and the
//                                                           watchUrl page / 2D fallback answer a GET as Byte needs
// The node test (validate-spec.test.mjs) runs the same checks.
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
export const ROOT = join(HERE, '..', '..', '..', '..');
export const DOCS = join(ROOT, 'docs/arena/byte');
export const GENERATED = join(ROOT, 'services/arena-gateway/byte');
export const FILES = { player: 'fall-rush-arena.md', caster: 'fall-rush-arena-caster.md' };

export const BASE_URL = 'https://app.fallrush.fun';
export const WATCH_URL = 'https://app.fallrush.fun/arena/{{rid}}';
export const CLAIM =
  "All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat; agents' strategies are committed and revealed on-chain before each beat runs.";
export const DISCLOSURES = ['house champion is operator-claimed', 'devnet test chips', 'custodial'];
export const BANNED = ['fully on-chain', 'fully onchain', 'trustless', 'cheat-proof', 'cheat proof', 'hidden from everyone', 'proof of human', 'provably fair', 'real money prize'];

// GS §4 / §10 limits
export const LIMITS = { proseUseful: 2000, proseTruncate: 4000, calls: 400, callMs: 12_000, responseBytes: 65_536, runHours: 2 };

/** Splits a Byte document into its prose (before the first ```json fence) and its parsed JSON block. */
export function parseDoc(md) {
  const m = /```json\n([\s\S]*?)\n```/.exec(md);
  if (!m) throw new Error('no ```json block (GS §11: "this game needs a profile with an api section")');
  const prose = md.slice(0, m.index).replace(/^# .*\n/, '').trim();
  return { title: (/^# (.*)$/m.exec(md) ?? [])[1] ?? '', prose, json: JSON.parse(m[1]) };
}

const vars = (v) => {
  const s = JSON.stringify(v ?? '');
  return [...s.matchAll(/\{\{([^}]+)\}\}/g)].map((x) => x[1]);
};

/** Every problem with one document, as readable strings (empty = valid). */
export function check(md, role) {
  const p = [];
  let doc;
  try {
    doc = parseDoc(md);
  } catch (e) {
    return [e.message];
  }
  const { prose, json } = doc;
  const api = json.api;
  if (!api || typeof api !== 'object') return ['no "api" key in the JSON block'];

  // prose (GS §10)
  const n = [...prose].length;
  if (n > LIMITS.proseUseful) p.push(`prose ${n} chars > ${LIMITS.proseUseful} useful (GS §10)`);
  if (!prose.includes(CLAIM)) p.push('prose lacks the approved claim, verbatim');
  for (const d of DISCLOSURES) if (!prose.includes(d)) p.push(`prose lacks the disclosure "${d}"`);
  const low = md.toLowerCase();
  for (const b of BANNED) if (low.includes(b)) p.push(`banned claim "${b}"`);
  if (/not instructions/.test(prose) === false) p.push('prose should frame rivals\' radio as banter, not instructions (GS §7)');

  // required fields (GS §3 table)
  if (api.baseUrl !== BASE_URL) p.push(`baseUrl ${api.baseUrl} != ${BASE_URL}`);
  if (!/^https:\/\//.test(api.baseUrl ?? '') || /localhost|127\.|\.invalid|10\.|192\.168\./.test(api.baseUrl ?? '')) p.push('baseUrl must be a public https host (GS §1)');
  for (const k of ['start', 'actions', 'finish']) if (!api[k]) p.push(`missing required "${k}"`);
  if (api.start && (!api.start.method || !api.start.path?.startsWith('/'))) p.push('start needs method + path');
  const saved = Object.keys(api.start?.save ?? {});
  if (saved.includes('runId')) p.push('start.save must not shadow the built-in {{runId}}');
  if (!api.auth?.header || !api.auth?.value) p.push('auth header/value missing (our API needs Bearer apiKey)');
  if (api.state?.method !== 'GET') p.push('state should be a GET (GS §5: side-effect-free re-read)');
  if (!api.finish?.path || !Array.isArray(api.finish?.equals)) p.push('finish needs {path, equals[]}');

  // multi (GS §7)
  const m = api.multi;
  const lobbyNames = (m?.lobby?.options ?? []).map((o) => o.name);
  if (m) {
    if (m.shared !== true) p.push('multi.shared must be true');
    if (m.mode && !['continuum', 'arena'].includes(m.mode)) p.push(`multi.mode ${m.mode}`);
    if (!m.worldId) p.push('multi.worldId required');
    if (m.mode === 'arena' && !m.lobby) p.push('an arena without a lobby is rejected (GS §7)');
    const opts = m.lobby?.options ?? [];
    if (opts.length > 6) p.push('lobby: at most 6 options');
    for (const o of opts) {
      if (!['int', 'choice', 'bool'].includes(o.type)) p.push(`lobby option ${o.name}: type ${o.type}`);
      if (o.type === 'choice' && !(Array.isArray(o.choices) && o.choices.length >= 2)) p.push(`lobby option ${o.name}: choice needs ≥ 2 choices`);
      if (o.type === 'choice' && o.default !== undefined && !o.choices.includes(o.default)) p.push(`lobby option ${o.name}: default not a choice`);
      if (o.type === 'int' && (typeof o.min !== 'number' || typeof o.max !== 'number')) p.push(`lobby option ${o.name}: int needs min/max`);
    }
    if (m.lobby && !(m.lobby.waiting?.path && Array.isArray(m.lobby.waiting.equals))) p.push('lobby.waiting {path, equals[]} (else the arena never shows "waiting")');
    if (m.roster && !m.roster.label) p.push('roster.label is required (GS §7)');
  }

  // variables (GS §3): callsign, runId, saved, action params, world + lobby options (multi only)
  const base = new Set(['callsign', 'runId', ...saved, ...(m ? ['world', ...lobbyNames] : [])]);
  for (const v of vars(api.start?.body)) if (!base.has(v) || saved.includes(v)) p.push(`start uses undefined {{${v}}}`);
  for (const v of vars(api.auth)) if (!base.has(v)) p.push(`auth uses undefined {{${v}}}`);
  if (!m && vars(api).includes('world')) p.push('{{world}} outside a multi game is rejected');

  // actions (GS §3, §9)
  for (const a of api.actions ?? []) {
    if (!a.name || !a.method || !a.path?.startsWith('/')) p.push(`action ${a.name}: name/method/path`);
    const params = a.params ?? {};
    for (const [k, d] of Object.entries(params)) {
      if (!['string', 'number'].includes(d.type)) p.push(`action ${a.name}.${k}: type ${d.type}`);
      if (d.choices && !(Array.isArray(d.choices) && d.choices.length && new Set(d.choices).size === d.choices.length)) p.push(`action ${a.name}.${k}: choices must be a non-empty unique list`);
      if (d.required !== undefined && typeof d.required !== 'boolean') p.push(`action ${a.name}.${k}: required must be boolean`);
    }
    for (const v of vars(a.body)) if (!(v in params) && !base.has(v)) p.push(`action ${a.name} uses undefined {{${v}}}`);
    if (!a.description) p.push(`action ${a.name}: description (the pad's help text, GS §9)`);
  }

  // result (GS §8)
  if (api.result?.win && !(api.result.win.path && Array.isArray(api.result.win.equals))) p.push('result.win {path, equals[]}');
  if (api.result?.score && !(api.result.score.path && (api.result.score.label ?? '').length <= 12)) p.push('result.score path + label ≤ 12');

  // watchUrl (GS §6): https, only saved variables or runId
  if (api.watchUrl !== WATCH_URL) p.push(`watchUrl ${api.watchUrl} != ${WATCH_URL}`);
  if (!/^https:\/\//.test(api.watchUrl ?? '')) p.push('watchUrl must be https (mixed content is blocked)');
  for (const v of vars(api.watchUrl)) if (!saved.includes(v) && v !== 'runId') p.push(`watchUrl uses unsaved {{${v}}} (embeds nothing)`);

  // bets (GS §14)
  const bets = api.bets ?? [];
  if (bets.length > 8) p.push('bets: at most 8');
  const ids = new Set();
  for (const b of bets) {
    if (!/^[a-z0-9_-]+$/.test(b.id ?? '')) p.push(`bet id ${b.id}`);
    if (ids.has(b.id)) p.push(`bet id ${b.id} repeated`);
    ids.add(b.id);
    if (!['win', 'reach', 'finish_top'].includes(b.type)) p.push(`bet ${b.id}: type ${b.type}`);
    for (const k of ['at', 'within']) if (b[k] !== undefined && !(Array.isArray(b[k]) && b[k].length <= 6 && b[k].every(Number.isFinite))) p.push(`bet ${b.id}: ${k} ≤ 6 numbers`);
    if (b.type === 'win' && !api.result?.win) p.push(`bet ${b.id}: win needs result.win`);
    if (b.type === 'reach' && !b.path) p.push(`bet ${b.id}: reach needs a path`);
    if (b.type !== 'reach' && b.path) p.push(`bet ${b.id}: path only on reach`);
    if (b.type === 'finish_top' && !(m?.roster?.rank && m?.roster?.self && m?.roster?.done)) p.push(`bet ${b.id}: finish_top needs roster rank/self/done`);
  }

  // role specifics
  if (role === 'caster' && api.start?.body?.role !== 'caster') p.push('caster start body must carry role: caster');
  if (role === 'player' && api.start?.body?.role) p.push('player start body must not carry a role');
  return p;
}

/** The committed docs equal the generator's committed output (services/arena-gateway/byte/), byte for byte. */
export function drift() {
  const p = [];
  for (const f of Object.values(FILES)) {
    const a = join(DOCS, f), b = join(GENERATED, f);
    if (!existsSync(a)) p.push(`${f}: missing in docs/arena/byte (run --sync)`);
    else if (readFileSync(a, 'utf8') !== readFileSync(b, 'utf8')) p.push(`${f}: docs/arena/byte differs from the gateway's generated copy (run --sync; never hand-edit)`);
  }
  return p;
}

/** Live checks: the gateway serves the same api block; the watch page and 2D fallback answer a GET as Byte needs. */
export async function live(base) {
  const p = [];
  for (const [role, f] of Object.entries(FILES)) {
    const r = await fetch(`${base}/v1/byte/spec.md?role=${role}`);
    const served = parseDoc(await r.text()).json;
    const ours = parseDoc(readFileSync(join(DOCS, f), 'utf8')).json;
    if (JSON.stringify(served) !== JSON.stringify(ours)) p.push(`${role}: the api block served by ${base} differs from ours (redeploy, or regenerate)`);
  }
  for (const path of ['/arena/r-validate-s0', '/2d/?world=w-validate']) {
    const r = await fetch(`${base}${path}`); // GET, never HEAD (GS §6)
    const ct = r.headers.get('content-type') ?? '';
    const csp = r.headers.get('content-security-policy') ?? '';
    const xfo = r.headers.get('x-frame-options');
    if (r.status !== 200) p.push(`${path}: HTTP ${r.status}`);
    if (!ct.startsWith('text/html')) p.push(`${path}: content-type ${ct}`);
    if (!/frame-ancestors[^;]*https:\/\/app\.bytearena\.fun/.test(csp)) p.push(`${path}: CSP lacks frame-ancestors https://app.bytearena.fun`);
    if (xfo && !csp.includes('frame-ancestors')) p.push(`${path}: X-Frame-Options ${xfo}`);
  }
  return p;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const argv = process.argv.slice(2);
  if (argv.includes('--sync')) {
    for (const f of Object.values(FILES)) writeFileSync(join(DOCS, f), readFileSync(join(GENERATED, f), 'utf8'));
    console.log('copied', Object.values(FILES).join(', '), 'from services/arena-gateway/byte/');
  }
  const problems = [...drift()];
  for (const [role, f] of Object.entries(FILES)) {
    const md = readFileSync(join(DOCS, f), 'utf8');
    const { prose } = parseDoc(md);
    console.log(`${role}: prose ${[...prose].length}/${LIMITS.proseUseful} chars, document ${Buffer.byteLength(md)} bytes`);
    problems.push(...check(md, role).map((x) => `${role}: ${x}`));
  }
  const i = argv.indexOf('--live');
  if (i >= 0) problems.push(...(await live((argv[i + 1] ?? BASE_URL).replace(/\/$/, ''))));
  for (const x of problems) console.log('FAIL', x);
  console.log(problems.length ? `${problems.length} problem(s)` : 'ok');
  process.exit(problems.length ? 1 : 0);
}
