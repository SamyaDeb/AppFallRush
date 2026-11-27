// Spectator frame stream v1 (services/arena-gateway/schema/frames.md): typed model + a validating parser.
// The parser never throws: an unknown `t` becomes {t:'unknown'}, a known `t` with bad fields becomes {t:'invalid'},
// and unknown extra fields are ignored. Pure (no DOM): Node's test runner imports it directly.
//
// Facts checked against the gateway code (frames.rs / view.rs / arena.rs / http.rs), where frames.md differs:
//  - the snapshot has no `frames` field: the ring's messages of beats ≥ from_beat follow it;
//  - `event.a` is 255 for "no actor" (round_end) and null for a champion-less end; round_start has map_key, tick 0;
//  - `chain` settle / abort have no beat; `crown` and `market` are not emitted yet (handled if they appear).

export const MOTOR = { GROUNDED: 1, DIVING: 2, DIVE_LANDING: 4, RESPAWNING: 8, STUMBLING: 16, BOT: 128 } as const;
export const STATE = { IN: 1, OUT: 2, DONE: 4, QUALIFIED: 8, ELIMINATED: 16, AGENT: 32 } as const;
export const LID = { IDLE: 0, LIT: 1, FLIPPED: 2, RETIRED: 3, RETIRE_WARN: 4 } as const;
/** map_key → round name (deal ids; core.ts ROUND_MAP) and the round number shown (each map is a fixed round). */
export const MAP_NAMES: Record<number, string> = { 0: 'Capsule Run', 1: 'Goo Tower', 2: 'Star Fountain', 3: 'Lid Flip', 254: 'Lobby' };
/** map_key → the board / map blob name (core.ts CHAIN_MAPS). */
export const MAP_FILES: Record<number, string> = { 0: 'BlockPartyDash', 1: 'GooTower', 2: 'StarScramble', 3: 'CrumbleShelf', 254: 'Lobby' };
export const NO_ACTOR = 255;
export const WORLD_MIN_BYTES = 1910;

export type SeatKind = 'BYTE' | 'HOUSE' | 'BOT' | 'CASTER';
export interface Seat { slot: number; id: string; name: string; kind: SeatKind | string; color: number; alive: boolean; out: boolean }
/** One player row: [slot, x_mm, y_mm, z_mm, yaw256, motor, state]. */
export type PRow = [number, number, number, number, number, number, number];

export interface Snapshot { t: 'snapshot'; v: number; world: string; match: string | null; format: string; rounds: string; round: number; round_name: string; mode: string; map_key: number; beat: number; tick: number; seats: Seat[]; world_bytes: string | null }
export interface Frame { t: 'frame'; tick: number; beat: number; pending: boolean; p: PRow[]; lids: string | null }
export interface GameEvent { t: 'event'; tick: number; kind: string; a: number | null; b: number | null; map_key: number | null; beat: number | null }
export interface Thought { slot: number; text: string }
export interface BeatMsg { t: 'beat'; beat: number; phase: string; deadline_s: number; thoughts: Thought[] }
export interface ChainMsg { t: 'chain'; kind: string; beat: number | null; slot: number | null; tx: string | null }
export interface Verify { t: 'verify'; beat: number; tick: number; hash: string; ok: boolean; unverified: boolean }
export interface Reload { t: 'reload'; beat: number; tick: number; hash: string; world_bytes: string; resync: boolean }
export interface Caster { t: 'caster'; action: string; highlight: string | null; focus: number | null }
export interface Market { t: 'market'; odds: Record<string, number> }
/** Radio line (doc 08 §6 `say`); not in the stream yet. */
export interface Say { t: 'say'; slot: number | null; id: string | null; text: string }
export interface Unknown { t: 'unknown'; type: string }
export interface Invalid { t: 'invalid'; type: string; reason: string }
export type Msg = Snapshot | Frame | GameEvent | BeatMsg | ChainMsg | Verify | Reload | Caster | Market | Say | Unknown | Invalid;

type Obj = Record<string, unknown>;
const isObj = (x: unknown): x is Obj => typeof x === 'object' && x !== null && !Array.isArray(x);
const isInt = (x: unknown): x is number => typeof x === 'number' && Number.isInteger(x);
const isNum = (x: unknown): x is number => typeof x === 'number' && Number.isFinite(x);
const str = (x: unknown, d = ''): string => (typeof x === 'string' ? x : d);
const optInt = (x: unknown): number | null => (isInt(x) ? x : null);
const optStr = (x: unknown): string | null => (typeof x === 'string' ? x : null);

class Bad extends Error {}
function need<T>(ok: boolean, v: T, why: string): T { if (!ok) throw new Bad(why); return v; }

function seat(x: unknown): Seat {
  need(isObj(x), 0, 'seat not an object');
  const s = x as Obj;
  need(isInt(s.slot) && (s.slot as number) >= 0 && (s.slot as number) < 12, 0, 'seat.slot');
  return { slot: s.slot as number, id: str(s.id), name: str(s.name, `#${(s.slot as number) + 1}`), kind: str(s.kind, 'BOT'), color: isInt(s.color) ? s.color : (s.slot as number), alive: s.alive !== false, out: s.out === true };
}
function prow(x: unknown): PRow {
  need(Array.isArray(x) && x.length >= 7 && x.slice(0, 7).every(isInt), 0, 'p row: 7 integers');
  const r = (x as number[]).slice(0, 7) as PRow;
  need(r[0] >= 0 && r[0] < 12, 0, 'p row slot 0..11');
  need(r[4] >= 0 && r[4] <= 255, 0, 'p row yaw 0..255');
  return r;
}

/** Parses one server message (a JSON string or an already-parsed value). Never throws. */
export function parseMessage(raw: unknown): Msg {
  let m: unknown = raw;
  if (typeof raw === 'string') { try { m = JSON.parse(raw); } catch { return { t: 'invalid', type: '?', reason: 'not JSON' }; } }
  if (!isObj(m) || typeof m.t !== 'string') return { t: 'invalid', type: '?', reason: 'no type' };
  const t = m.t;
  try {
    switch (t) {
      case 'snapshot':
        need(typeof m.world === 'string' || typeof m.world === 'number', 0, 'snapshot.world');
        need(isInt(m.beat) && isInt(m.tick) && isInt(m.map_key), 0, 'snapshot beat/tick/map_key');
        need(Array.isArray(m.seats), 0, 'snapshot.seats');
        return { t, v: isInt(m.v) ? m.v : 1, world: String(m.world), match: optStr(m.match), format: str(m.format), rounds: str(m.rounds), round: isInt(m.round) ? m.round : 0, round_name: str(m.round_name), mode: str(m.mode), map_key: m.map_key as number, beat: m.beat as number, tick: m.tick as number, seats: (m.seats as unknown[]).map(seat), world_bytes: optStr(m.world_bytes) };
      case 'frame':
        need(isInt(m.tick) && (m.tick as number) >= 0 && isInt(m.beat) && (m.beat as number) >= 0, 0, 'frame tick/beat');
        need(Array.isArray(m.p), 0, 'frame.p');
        need(m.lids === undefined || m.lids === null || typeof m.lids === 'string', 0, 'frame.lids');
        return { t, tick: m.tick as number, beat: m.beat as number, pending: m.pending === true, p: (m.p as unknown[]).map(prow), lids: optStr(m.lids) };
      case 'event':
        need(typeof m.kind === 'string', 0, 'event.kind');
        need(m.tick === undefined || isInt(m.tick), 0, 'event.tick');
        return { t, tick: isInt(m.tick) ? m.tick : 0, kind: m.kind as string, a: optInt(m.a), b: optInt(m.b), map_key: optInt(m.map_key), beat: optInt(m.beat) };
      case 'beat':
        need(isInt(m.beat), 0, 'beat.beat');
        return { t, beat: m.beat as number, phase: str(m.phase), deadline_s: isNum(m.deadline_s) ? Math.max(0, m.deadline_s) : 0,
          thoughts: Array.isArray(m.thoughts) ? (m.thoughts as unknown[]).filter((x): x is Obj => isObj(x) && isInt(x.slot) && typeof x.text === 'string').map((x) => ({ slot: x.slot as number, text: x.text as string })) : [] };
      case 'chain':
        need(typeof m.kind === 'string', 0, 'chain.kind');
        return { t, kind: m.kind as string, beat: optInt(m.beat), slot: optInt(m.slot), tx: optStr(m.tx) };
      case 'verify':
        need(isInt(m.beat) && isInt(m.tick) && typeof m.ok === 'boolean', 0, 'verify beat/tick/ok');
        return { t, beat: m.beat as number, tick: m.tick as number, hash: str(m.hash), ok: m.ok as boolean, unverified: m.unverified === true };
      case 'reload':
        need(isInt(m.beat) && isInt(m.tick) && typeof m.world_bytes === 'string', 0, 'reload beat/tick/world_bytes');
        return { t, beat: m.beat as number, tick: m.tick as number, hash: str(m.hash), world_bytes: m.world_bytes as string, resync: m.resync === true };
      case 'caster':
        return { t, action: str(m.action), highlight: optStr(m.highlight), focus: optInt(m.focus) };
      case 'market': {
        need(isObj(m.odds), 0, 'market.odds');
        const odds: Record<string, number> = {};
        for (const [k, v] of Object.entries(m.odds as Obj)) if (isNum(v)) odds[k] = v;
        return { t, odds };
      }
      case 'say':
        need(typeof m.text === 'string', 0, 'say.text');
        return { t, slot: optInt(m.slot), id: optStr(m.id), text: m.text as string };
      default:
        return { t: 'unknown', type: t };
    }
  } catch (e) {
    if (e instanceof Bad) return { t: 'invalid', type: t, reason: e.message };
    return { t: 'invalid', type: t, reason: String(e) };
  }
}

// ---------------------------------------------------------------- byte helpers
export function b64bytes(s: string): Uint8Array {
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}
/** `lids`: one nibble per lid, low nibble first. A trailing padding nibble (odd lid count) decodes as one more lid:
 *  pass `count` to cut it when the lid count is known. */
export function decodeLids(s: string, count?: number): number[] {
  const b = b64bytes(s);
  const n = Math.min(count ?? b.length * 2, b.length * 2);
  return Array.from({ length: n }, (_, i) => (b[i >> 1] >> ((i & 1) * 4)) & 15);
}

/** The players in canonical World bytes (rush_core World::to_bytes): header 22 B, 12 × 115 B players
 *  (MotorState pos @0, yaw @24, flags @25, stun @26; Player.flags @33; SlotRules.flags @46). Positions only:
 *  the browser reads the World, it never steps it. */
export interface WorldPlayers { tick: number; mapKey: number; rows: PRow[] }
export function worldPlayers(b: Uint8Array): WorldPlayers | null {
  if (b.length < WORLD_MIN_BYTES) return null;
  const d = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const rows: PRow[] = [];
  for (let s = 0; s < 12; s++) {
    const o = 22 + s * 115;
    if (!(b[o + 33] & 1)) continue;
    rows.push([s, d.getInt32(o, true), d.getInt32(o + 4, true), d.getInt32(o + 8, true), b[o + 24], b[o + 25], b[o + 46]]);
  }
  return { tick: d.getUint32(1, true), mapKey: b[7], rows };
}
/** Director fields of a World (offsets as core.ts worldInfo): phase @1769, rush start tick @1774. */
export function worldRound(b: Uint8Array): { mapKey: number; phase: number; rushTick: number; rushEnd: number; qualifyCount: number } | null {
  if (b.length < WORLD_MIN_BYTES) return null;
  const d = new DataView(b.buffer, b.byteOffset, b.byteLength);
  return { mapKey: b[7], phase: b[1769], rushTick: d.getUint32(1774, true), rushEnd: d.getUint32(1778, true), qualifyCount: b[1787] };
}
