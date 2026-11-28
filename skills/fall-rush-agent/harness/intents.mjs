// Intent catalogue and the `/v1/act` parser, mirrored from the gateway so the local harness refuses exactly what the
// gateway refuses, with the same sentences:
//   codes, modes, rival targets   crates/rush-core/src/bots/intent.rs (`code`, `intent_mode`, `targets_rival`)
//   arg kinds, words, parse       services/arena-gateway/src/intents.rs (`arg_kind`, REGIONS…STARS, `legal`, `parse`,
//                                 `render`)
// test/intents.test.mjs checks this table against both Rust sources, and test/parity.test.mjs checks the parser's
// refusals against the gateway's on a committed fixture.

/** Map modes (crates/rush-core/src/mapblob: RACE 1, SURVIVAL 2, SKILL 3, FINAL 4; maps/*.inspect.txt). */
export const MODES = { race: 1, survival: 2, skill: 3, final: 4 };

export const REGIONS = ['N', 'NE', 'E', 'SE', 'S', 'SW', 'W', 'NW', 'CENTER'];
export const ROUTES = ['fast', 'safe', 'left', 'right'];
export const SIDES = ['left', 'right'];
export const SHELVES = ['upper', 'lower'];
export const STARS = ['golden', 'nearest', 'far_side'];

/** [name, code, mode, arg_kind], in code order (`legal()` lists them in this order). */
export const INTENTS = [
  ['take_route', 1, 'race', 'route'],
  ['draft', 2, 'race', 'rival'],
  ['block', 3, 'race', 'rival'],
  ['patient', 4, 'race', 'none'],
  ['all_in', 5, 'race', 'none'],
  ['spiral', 10, 'survival', 'side'],
  ['rush_checkpoint', 11, 'survival', 'none'],
  ['steady_climb', 12, 'survival', 'none'],
  ['knock_down', 13, 'survival', 'rival'],
  ['camp_fountain', 20, 'skill', 'none'],
  ['hunt_star', 21, 'skill', 'star'],
  ['rob', 22, 'skill', 'rival'],
  ['turntable_hold', 23, 'skill', 'none'],
  ['go_region', 30, 'final', 'region'],
  ['hold_ground', 31, 'final', 'none'],
  ['hunt', 32, 'final', 'rival'],
  ['take_shelf', 33, 'final', 'shelf'],
  ['bait', 34, 'final', 'rival'],
].map(([name, code, mode, arg_kind]) => ({ name, code, mode, arg_kind }));

export const AUTO = { code: 0, arg: -1 };

export function byName(name) {
  return INTENTS.find((i) => i.name === name);
}
export function byCode(code) {
  return INTENTS.find((i) => i.code === code);
}

export function words(kind) {
  return { region: REGIONS, route: ROUTES, side: SIDES, shelf: SHELVES, star: STARS }[kind] ?? [];
}

/** `intents::legal`: auto, then the current mode's intents. `mode` is the StateView word ("race", …, "none"). */
export function legal(mode) {
  return [{ name: 'auto', arg_kind: 'none' }, ...INTENTS.filter((i) => i.mode === mode).map((i) => ({ name: i.name, arg_kind: i.arg_kind }))];
}

/** A JSON number as serde_json's `Number::to_string` prints it after the gateway parses what JSON.stringify sent:
 *  integer text within i64 / u64 stays as is; anything else is an f64 in ryu's format (shortest digits, plain
 *  between 1e-5 and 1e16 with a `.0` on whole numbers, else `1e+20` / `1.5e-7`). Pinned against serde_json by
 *  services/arena-gateway/tests/skill_fixture.rs `serde_number_text_matches_the_skill_mirror`. */
export function serdeNumber(n) {
  if (!Number.isFinite(n)) return null; // JSON.stringify sends null
  const s = JSON.stringify(n);
  if (/^-?\d+$/.test(s)) {
    const b = BigInt(s);
    if (b >= -(2n ** 63n) && b <= 2n ** 64n - 1n) return s;
  }
  const [m, e] = Math.abs(n).toExponential().split('e');
  const d = m.replace('.', '');
  const kk = Number(e) + 1; // where the decimal point goes in the digits
  let out;
  if (kk >= d.length && kk <= 16) out = `${d}${'0'.repeat(kk - d.length)}.0`;
  else if (kk > 0 && kk <= 16) out = `${d.slice(0, kk)}.${d.slice(kk)}`;
  else if (kk > -5 && kk <= 0) out = `0.${'0'.repeat(-kk)}${d}`;
  else out = `${d[0]}${d.length > 1 ? `.${d.slice(1)}` : ''}e${kk - 1 < 0 ? '-' : '+'}${Math.abs(kk - 1)}`;
  return (n < 0 ? '-' : '') + out;
}

/** Byte keeps a whole-string placeholder's type: numbers and bools arrive as such (byte.rs `arg_text`). */
export function argText(v) {
  if (v === null || v === undefined) return null;
  if (typeof v === 'string') return v;
  if (typeof v === 'number') return serdeNumber(v);
  if (typeof v === 'boolean') return String(v);
  return null;
}

// Rust `str::trim`: the Unicode White_Space set (JS `trim` differs: it strips U+FEFF and keeps U+0085)
const WS = '\t\n\u000b\u000c\r \u0085                 　';
export function rustTrim(s) {
  let a = 0;
  let b = s.length;
  while (a < b && WS.includes(s[a])) a++;
  while (b > a && WS.includes(s[b - 1])) b--;
  return s.slice(a, b);
}

/** Rust `eq_ignore_ascii_case`: only A–Z fold. */
export function eqIgnoreAsciiCase(a, b) {
  const f = (x) => x.replace(/[A-Z]/g, (c) => String.fromCharCode(c.charCodeAt(0) + 32));
  return a.length === b.length && f(a) === f(b);
}

function noneArg(v) {
  const a = argText(v);
  if (a === null) return null;
  const t = rustTrim(a);
  return t === '' || t === '{{arg}}' ? null : t;
}

/**
 * `intents::parse`. `ctx` = { mode, slot, rivalSlot(id) → slot | undefined, aliveIds: string[] (alive seats but
 * you), valid(code, arg) → bool (rush-core `intent_valid` on the beat-start World) }.
 * Returns { ok: true, intent: {code, arg} } or { ok: false, error }.
 */
export function parse(ctx, name, arg) {
  name = rustTrim(String(name ?? ''));
  if (name === 'auto') return { ok: true, intent: AUTO };
  const names = () => legal(ctx.mode).map((l) => l.name).join(', ');
  const d = byName(name);
  if (!d) return { ok: false, error: `unknown intent "${name}"; legal now: ${names()}` };
  if (d.mode !== ctx.mode) return { ok: false, error: `${name} is not legal in this round; legal now: ${names()}` };
  const a = noneArg(arg);
  const alive = ctx.aliveIds.join(', ');
  let code = -1;
  if (d.arg_kind === 'rival') {
    const s = a === null ? undefined : ctx.rivalSlot(a);
    if (s === undefined || s >= 12 || s === ctx.slot) return { ok: false, error: `${name} needs a rival id; alive rivals: ${alive}` };
    code = s;
  } else if (d.arg_kind !== 'none') {
    const ws = words(d.arg_kind);
    const i = a === null ? -1 : ws.findIndex((w) => eqIgnoreAsciiCase(w, a));
    if (i < 0) return { ok: false, error: `${name} needs one of: ${ws.join(', ')}` };
    code = i;
  }
  const intent = { code: d.code, arg: code };
  if (!ctx.valid(intent.code, intent.arg)) return { ok: false, error: `${name} is not possible now; alive rivals: ${alive}` };
  return { ok: true, intent };
}

/** `intents::render`: "auto", "all_in", "hunt seat-3", "go_region NE". */
export function render(intent, slotId) {
  if (intent.code === 0) return 'auto';
  const d = byCode(intent.code);
  if (!d) return 'auto';
  if (d.arg_kind === 'none') return d.name;
  if (d.arg_kind === 'rival') return `${d.name} ${slotId(Math.max(0, intent.arg))}`;
  const w = words(d.arg_kind)[Math.max(0, intent.arg)];
  return w ? `${d.name} ${w}` : d.name;
}
