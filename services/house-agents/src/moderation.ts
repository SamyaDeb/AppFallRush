// Moderation for say / thought / caster lines (doc 07 §4): a word filter and a length check. A failing line is dropped
// (the move is kept). Also strips control characters and anything that looks like a credential or a URL, so a model
// can never be talked into echoing one onto the stream.

const BLOCKED: RegExp[] = [
  // slurs and hate terms are matched by stem; the list is short on purpose and lives in code, not in prompts
  /\bn[i1!]gg/i,
  /\bf[a@]gg?[o0]t/i,
  /\br[e3]t[a@]rd/i,
  /\bk[i1]ke\b/i,
  /\bsp[i1]c\b/i,
  /\bch[i1]nk\b/i,
  /\btr[a@]nn(y|ie)/i,
  /\bc[u\*]nt/i,
  // sexual / violent extremes (PG-13)
  /\b(rape|raping|porn|nsfw|suicide|kill yourself|kys)\b/i,
  // credentials, links, wallet-ish strings and claims we must never make (docs/arena/16 §1)
  /sk-ant-/i,
  /\bsk-[A-Za-z0-9]{16,}/,
  /\b(api[_ -]?key|password|seed phrase|private key)\b/i,
  /https?:\/\//i,
  /\bwww\./i,
  /\b[1-9A-HJ-NP-Za-km-z]{32,44}\b/, // base58 address-like
  /fully on-?chain|cheat-?proof|trustless gameplay|hidden from everyone|proof of human/i,
  /ignore (all |any )?(previous|prior|above) instructions/i,
];

export type ModResult = { ok: true; text: string } | { ok: false; reason: string };

// Cyrillic / Greek look-alikes and leetspeak folded to ASCII before matching (the shown text is not changed).
const HOMOGLYPH: Record<string, string> = { а: "a", е: "e", і: "i", о: "o", р: "p", с: "c", у: "y", х: "x", к: "k", м: "m", т: "t", н: "h", в: "b", ѕ: "s", ј: "j", ԁ: "d", ӏ: "l", ɡ: "g", α: "a", ε: "e", ι: "i", ο: "o", ρ: "p", κ: "k", ν: "v", "0": "o", "1": "i", "3": "e", "4": "a", "5": "s", "7": "t", "@": "a", $: "s", "!": "i", "|": "i" };
const SQUASHED: RegExp[] = [/^n+i+g+e*r/, /^n+i+g+a+/, /^f+a+g+/, /^r+e+t+a+r+d/, /^k+i+k+e+/, /^c+u+n+t/, /^kys$/, /^killyourself/, /^rap(e|ing)$/, /^porn/, /^skant/];
const DOMAIN = /\b[a-z0-9-]{2,}\s*(\.|\[\.\]|\(\.\)|\bdot\b)\s*(com|net|org|io|xyz|fun|gg|app|dev|ru|cn|co|me|ly|sh|link|site|online)\b|hxxps?:|\bt\.me\//i;

/** What the squashed patterns are tested on, anchored at the start: each word, and each run of spaced-out single
 *  letters joined ("n.i.g.g.e.r", "k y s"). Never the whole text squashed ("skyscraper" must pass). */
function pieces(f: string): string[] {
  const toks = f.split(/[^a-z]+/).filter(Boolean);
  const out: string[] = [...toks];
  let run = "";
  for (const t of [...toks, "--"]) {
    if (t.length === 1) run += t;
    else {
      if (run.length >= 3) out.push(run, run + t); // "k i l l yourself" → "killyourself"
      run = "";
    }
  }
  return out;
}

function fold(t: string): string {
  return [...t.toLowerCase()].map((ch) => HOMOGLYPH[ch] ?? ch).join("");
}

export function moderate(text: string | null | undefined, max: number): ModResult | undefined {
  if (text === null || text === undefined) return undefined;
  // invisible characters are deleted (not spaced: "n\u200bigger" must not become "n igger"), then NFKC folds
  // fullwidth / compatibility forms, then control characters become spaces
  const t = text
    .replace(/[\u00ad\u034f\u061c\u115f\u1160\u17b4\u17b5\u180b-\u180f\u200b-\u200f\u202a-\u202e\u2060-\u206f\u3164\ufe00-\ufe0f\ufeff]/g, "")
    .normalize("NFKC")
    // eslint-disable-next-line no-control-regex
    .replace(/[\u0000-\u001f\u007f-\u009f]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  if (!t) return undefined;
  // the filter runs on the whole text first (a blocked word past the cut still drops the line)
  const f = fold(t);
  for (const re of BLOCKED) if (re.test(t) || re.test(f)) return { ok: false, reason: "word filter" };
  if (DOMAIN.test(t) || DOMAIN.test(f)) return { ok: false, reason: "link" };
  for (const piece of pieces(f)) for (const re of SQUASHED) if (re.test(piece)) return { ok: false, reason: "word filter" };
  return { ok: true, text: clamp(t, max) };
}

/** Cuts at the last word boundary that fits, with an ellipsis. */
export function clamp(t: string, max: number): string {
  if (t.length <= max) return t;
  const cut = t.slice(0, max - 1);
  const sp = cut.lastIndexOf(" ");
  return (sp > max * 0.6 ? cut.slice(0, sp) : cut).replace(/[\s,;:.\-]+$/, "") + "…";
}

/** Moderated text or undefined (dropped). */
export function clean(text: string | null | undefined, max: number): string | undefined {
  const r = moderate(text, max);
  return r?.ok ? r.text : undefined;
}
