#!/usr/bin/env node
// Local Fall Rush Arena match, offline, on rush_core.wasm (built from crates/rush-core-wasm with the `skill` feature:
// node harness/build-wasm.mjs). The match is stepped the way the gateway previews it (services/arena-gateway/src/sim.rs,
// mirrored in crates/rush-core-wasm/src/skill.rs): same setup from a 32-byte seed, same beats (`beat_boundary`), same
// intent rule (a seat's intent if `intent_valid` on the beat-start World, else AUTO). Intents are parsed with the
// gateway's `/v1/act` rules (harness/intents.mjs). test/parity.test.mjs proves the per-beat World hashes equal the
// gateway preview's on a committed fixture.
//
// What is local-only: no chain (onchain fields are null), no radio moderation, events are a short harness summary,
// one seat per policy, no lobby. The StateView has the same shape as the gateway's (services/arena-gateway/schema/
// stateview.json, PlayerView), with the facts the gateway fills today.
//
//   node harness/local-sim.mjs [--seed 1] [--rounds full|final_only]     plays one match of house bots, prints a summary
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import * as I from './intents.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
export const ROOT = join(HERE, '..', '..', '..');
export const WASM_PATH = process.env.FALL_RUSH_WASM ?? join(HERE, 'rush_core_skill.wasm');
/** Program map slots 0..3 = deal ids 0..3, then the lobby (tools/p7/replay-check.mjs NAMES). */
export const MAP_NAMES = ['BlockPartyDash', 'GooTower', 'StarScramble', 'CrumbleShelf', 'Lobby'];
const ROUND_NAMES = ['Lobby', 'Capsule Run (Race)', 'Goo Tower (Survival)', 'Star Fountain (Skill)', 'Lid Flip (Final)']; // frames.rs
export const SLOTS = 12;
export const DEADLINE_MS = 10_000; // ARENA_BEAT_DEADLINE_MS default: "You have 10 s per beat" (byte.rs prose)

let engine;
/** Loads the wasm once (maps from `maps/`, or FALL_RUSH_MAPS). */
export async function loadEngine(wasmPath = WASM_PATH) {
  if (engine) return engine;
  if (!existsSync(wasmPath)) throw new Error(`${wasmPath} is missing: run \`node skills/fall-rush-agent/harness/build-wasm.mjs\` first`);
  const { instance } = await WebAssembly.instantiate(readFileSync(wasmPath), {});
  const x = instance.exports;
  if (!x.rs_new) throw new Error(`${wasmPath} has no rs_* exports: build it with --features skill (harness/build-wasm.mjs)`);
  const put = (b) => {
    const p = x.rc_alloc(b.length);
    new Uint8Array(x.memory.buffer, p, b.length).set(b);
    return p;
  };
  // every *.mapblob of the maps dir in sorted path order, as the gateway's MapSet::load reads them (sim.rs)
  const mapsDir = process.env.FALL_RUSH_MAPS ?? join(ROOT, 'maps');
  const files = readdirSync(mapsDir).filter((n) => n.endsWith('.mapblob')).sort();
  for (const n of MAP_NAMES) if (!files.includes(`${n}.mapblob`)) throw new Error(`${mapsDir}/${n}.mapblob is missing`);
  for (const n of files) {
    const b = readFileSync(join(mapsDir, n));
    if (x.rs_map(put(b), b.length) !== 0) throw new Error(`bad map blob ${n}`);
  }
  const io = x.rc_alloc(64);
  const out = x.rc_alloc(65536);
  engine = { x, put, io, out };
  return engine;
}

/** A 32-byte match seed from a number or string (any seed is a valid match; the gateway's comes from the chain). */
export function seedBytes(seed) {
  if (seed instanceof Uint8Array && seed.length === 32) return seed;
  if (typeof seed === 'string' && /^[0-9a-f]{64}$/i.test(seed)) return Uint8Array.from(Buffer.from(seed, 'hex'));
  return new Uint8Array(createHash('sha256').update(`fall-rush-agent:${seed}`).digest());
}

/**
 * One local match. `seats[s]` = { id, name, decide(view) } (decide may be async; it returns {intent, arg?, say?}).
 * Seats without `decide` play AUTO. Options: seed, rounds ('full' | 'final_only'), deadlineMs, retry (one corrected
 * act after a refusal, like `/v1/act` which answers a refusal at once), stopWhenOut (slots: stop once all are out).
 */
export class LocalMatch {
  constructor(e, { seats, seed = 1, rounds = 'full', deadlineMs = DEADLINE_MS, retry = true, stopWhenOut = null }) {
    this.e = e;
    this.seats = Array.from({ length: SLOTS }, (_, s) => ({ id: `seat-${s}`, name: `Seat ${s}`, ...(seats?.[s] ?? {}) }));
    this.rounds = rounds;
    this.agentMask = 0xfff;
    let finalAlive = -1;
    if (rounds === 'final_only') {
      // arena.rs `create`: the Final takes the first three agent seats; agent_mask = those
      this.agentMask = finalAlive = 0b111;
    }
    this.seed = seedBytes(seed);
    const { x, put } = e;
    this.h = x.rs_new(put(this.seed), this.agentMask, finalAlive);
    if (this.h < 0) throw new Error('rs_new failed (maps not registered?)');
    this.deadlineMs = deadlineMs;
    this.retry = retry;
    this.stopWhenOut = stopWhenOut;
    this.beat = 0;
    this.moves = 0;
    this.applied = Array(SLOTS).fill(I.AUTO);
    this.events = [];
    this.radio = [];
    this.stats = Array.from({ length: SLOTS }, () => ({ decisions: 0, illegal: 0, refusedDecisions: 0, auto: 0, late: 0, errors: 0, refusals: [], byMode: {} }));
    this.prevAlive = null;
  }

  free() {
    this.e.x.rs_free(this.h);
  }
  id(s) {
    return this.seats[s].id;
  }
  done() {
    return this.e.x.rs_done(this.h) === 1;
  }
  hash() {
    return BigInt.asUintN(64, this.e.x.rs_hash(this.h)).toString(16).padStart(16, '0');
  }
  live() {
    return this.e.x.rs_live(this.h, this.agentMask);
  }
  /** Raw facts from the wasm for `slot` (see crates/rush-core-wasm/src/skill.rs `view`). */
  raw(slot = 0) {
    const { x, out } = this.e;
    const n = x.rs_view(this.h, slot, out, 65536);
    return JSON.parse(Buffer.from(new Uint8Array(x.memory.buffer, out, n)).toString('utf8'));
  }
  records() {
    const { x, io } = this.e;
    x.rs_records(this.h, io);
    return Buffer.from(new Uint8Array(x.memory.buffer, io, 24)).toString('hex');
  }

  /** The `/v1/act` parser on the World now (the beat-start World while a beat is open). */
  parse(slot, name, arg) {
    const r = this.raw(slot);
    const ids = new Map(this.seats.map((s, i) => [s.id, i]));
    return I.parse(
      {
        mode: r.mode,
        slot,
        rivalSlot: (id) => ids.get(id),
        aliveIds: this.seats.map((_, i) => i).filter((i) => i !== slot && (r.alive >> i) & 1).map((i) => this.id(i)),
        valid: (code, a) => this.e.x.rs_valid(this.h, slot, code, a) === 1,
      },
      name,
      I.argText(arg),
    );
  }

  /** The PlayerView for `slot` (services/arena-gateway/src/view.rs `player`, schema/stateview.json PlayerView). */
  view(slot, { phase, error = null, raw } = {}) {
    const r = raw ?? this.raw(slot);
    const alive = ((r.alive >> slot) & 1) === 1;
    const ended = r.done;
    const ph = ended ? 'ended' : !alive ? 'spectating' : (phase ?? 'resolving');
    const P = r.players;
    // view.rs `ranks`: alive first, then qualified, then the round metric, then slot
    const order = P.filter((p) => (r.roster >> p.slot) & 1).sort((a, b) => ((r.alive >> a.slot) & 1 ? 0 : 1) - ((r.alive >> b.slot) & 1 ? 0 : 1) || (a.qualified ? 0 : 1) - (b.qualified ? 0 : 1) || b.metric - a.metric || a.slot - b.slot);
    const rank = Array(SLOTS).fill(0);
    order.forEach((p, i) => (rank[p.slot] = i + 1));
    const seen = (s) => (this.moves === 0 ? null : I.render(this.applied[s], (t) => this.id(t)));
    const me = P[slot];
    const you = { id: this.id(slot), name: this.seats[slot].name, kind: 'BYTE', slot, alive, qualified: me.qualified, intent: seen(slot), height_m: me.height_m, falls: me.falls, hits: me.hits };
    if (r.mode === 'race') you.checkpoint = me.checkpoint;
    if (r.mode === 'skill') you.stars = Math.max(0, me.score);
    const rivals = this.seats.map((s, i) => {
      const q = P[i];
      const a = ((r.alive >> i) & 1) === 1;
      const v = { id: s.id, name: s.name, kind: s.kind ?? (i === slot ? 'BYTE' : 'HOUSE'), alive: a, out: !a, qualified: q.qualified, is_you: i === slot, rank: rank[i], score: r.mode === 'skill' ? Math.max(0, q.score) : 0, height_m: q.height_m, intent_seen: seen(i) };
      if (i !== slot) v.distance_m = q.distance_m;
      return v;
    });
    const facts = r.round_facts;
    if (facts.skill?.carriers) {
      // view.rs: carriers by stars (desc), then seat id
      facts.skill.carriers = facts.skill.carriers.map((s) => [P[s].score, this.id(s)]).sort((a, b) => b[0] - a[0] || (a[1] < b[1] ? -1 : a[1] > b[1] ? 1 : 0)).map((x) => x[1]);
    }
    let roundsSurvived;
    const e = P[slot].elim >> 4;
    if (e > 0) roundsSurvived = e - 1;
    else if (ended) roundsSurvived = 4;
    else roundsSurvived = Math.max(0, r.round - 1);
    const champ = ended && r.champion === slot;
    return {
      view: 'player', status: ended ? 'finished' : 'running', phase: ph, format: 'league', rounds: this.rounds,
      round: r.round, round_name: ROUND_NAMES[r.round], mode: r.mode, beat: this.beat, moves: this.moves,
      deadline_s: ph === 'decide' ? this.deadlineMs / 1000 : null,
      onchain: { match: null, beat: null, last_tx: null }, events: this.events.slice(-10), error,
      applied_to_beat: null, you, rivals, round_facts: facts, radio: this.radio.slice(-3),
      plan: { sealed: false, revealed: null },
      legal_intents: alive && !ended ? I.legal(r.mode) : [],
      result: { champion: champ, rounds_survived: roundsSurvived, place: ended ? (champ ? 1 : null) : null, crown_vault: null },
    };
  }

  /** Asks a live seat. The intent it chose, or null (no policy, refused, late, threw): the seat plays AUTO and is in
   *  the beat's auto mask, as a seat without a valid reveal is in `Sim::gate`. */
  async ask(slot, raw) {
    const seat = this.seats[slot];
    const st = this.stats[slot];
    if (!seat.decide) return null;
    st.decisions++;
    const bm = (st.byMode[raw.mode] ??= { decisions: 0, illegal: 0, auto: 0 });
    bm.decisions++;
    const auto = () => {
      st.auto++;
      bm.auto++;
      return null;
    };
    let error = null;
    // one deadline for the beat, shared by the first answer and a corrected one (the gateway's window is per beat)
    const until = performance.now() + this.deadlineMs;
    const LATE = Symbol('late');
    for (let attempt = 0; attempt < (this.retry ? 2 : 1); attempt++) {
      const v = this.view(slot, { phase: 'decide', error, raw });
      let d;
      let timer;
      try {
        const late = new Promise((r) => {
          timer = setTimeout(() => r(LATE), Math.max(0, until - performance.now()));
          timer.unref?.();
        });
        d = await Promise.race([Promise.resolve().then(() => seat.decide(v)), late]);
      } catch (err) {
        st.errors++;
        if (st.refusals.length < 20) st.refusals.push({ beat: this.beat, mode: raw.mode, error: `decide threw: ${err?.message ?? err}` });
        return auto();
      } finally {
        clearTimeout(timer);
      }
      if (d === LATE || performance.now() > until) {
        st.late++; // the gateway closes the beat at the deadline: a late act would miss it
        return auto();
      }
      if (d?.say) {
        const t = String(d.say).replace(/[\u0000-\u001f\u007f]/g, '').slice(0, 120); // arena.rs `clip`
        if (t) this.radio.push({ from: seat.id, text: t });
      }
      const p = this.parse(slot, d?.intent, d?.arg);
      if (p.ok) {
        if (p.intent.code === 0) {
          st.auto++;
          bm.auto++;
        }
        return p.intent;
      }
      st.illegal++;
      if (attempt === 0) st.refusedDecisions++;
      bm.illegal++;
      this.refused[slot] = p.error;
      if (st.refusals.length < 20) st.refusals.push({ beat: this.beat, mode: v.mode, intent: d?.intent ?? null, arg: d?.arg ?? null, error: p.error });
      error = p.error;
    }
    return auto();
  }

  /** Plays one beat: asks every live seat (in parallel), gates, steps. Returns the beat record. */
  async step() {
    const { x, put } = this.e;
    const raw0 = this.raw(0);
    if (this.prevAlive === null) this.prevAlive = raw0.alive;
    const live = this.live();
    this.refused = {};
    const revealed = new Uint8Array(24).fill(0xff);
    const asks = [];
    for (let s = 0; s < SLOTS; s++) {
      if ((live >> s) & 1) asks.push(this.ask(s, this.raw(s)).then((i) => i && revealed.set([i.code, i.arg & 0xff], s * 2)));
    }
    await Promise.all(asks);
    const auto = x.rs_gate(this.h, this.agentMask, put(revealed));
    const rec = this.records();
    for (let s = 0; s < SLOTS; s++) this.applied[s] = { code: parseInt(rec.slice(s * 4, s * 4 + 2), 16), arg: ((parseInt(rec.slice(s * 4 + 2, s * 4 + 4), 16) << 24) >> 24) };
    const startTick = x.rs_tick(this.h);
    const ticks = x.rs_run_beat(this.h);
    const b = { beat: this.beat, start_tick: startTick, ticks, live, auto, refused: this.refused, records: rec, hash: this.hash() };
    this.beat++;
    this.moves++;
    const r = this.raw(0);
    const gone = this.prevAlive & ~r.alive;
    for (let s = 0; s < SLOTS; s++) if ((gone >> s) & 1) this.events.push(`${this.id(s)} is out (round ${Math.max(1, raw0.round)})`);
    this.prevAlive = r.alive;
    if (r.done && r.champion < SLOTS) this.events.push(`${this.id(r.champion)} is the champion`);
    return b;
  }

  /** Plays to the end (or until every `stopWhenOut` slot is out). */
  async play({ onBeat, maxBeats = 1000 } = {}) {
    while (!this.done() && this.beat < maxBeats) {
      const b = await this.step();
      onBeat?.(b, this);
      if (this.stopWhenOut) {
        const alive = this.raw(0).alive;
        if (this.stopWhenOut.every((s) => !((alive >> s) & 1))) break;
      }
    }
    return this.summary();
  }

  summary() {
    const r = this.raw(0);
    return {
      seed: Buffer.from(this.seed).toString('hex'), beats: this.beat, tick: r.tick, done: r.done,
      champion: r.done && r.champion < SLOTS ? this.id(r.champion) : null,
      seats: this.seats.map((s, i) => ({ id: s.id, rounds_survived: this.view(i, { raw: this.raw(i) }).result.rounds_survived, champion: r.done && r.champion === i, ...this.stats[i] })),
    };
  }
}

/** Loads an agent module: default export `decide(view)`, or a named `decide`. */
export async function loadAgent(path) {
  const m = await import(pathToFileURL(path).href);
  const decide = m.default?.decide ?? m.decide ?? m.default;
  if (typeof decide !== 'function') throw new Error(`${path}: export default function decide(view) { return {intent, arg} }`);
  return { decide, name: m.name ?? m.default?.name ?? null };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const opt = (k, d) => {
    const i = process.argv.indexOf(`--${k}`);
    return i > 0 ? process.argv[i + 1] : d;
  };
  const { houseSeats } = await import('./house-bots.mjs');
  const e = await loadEngine();
  const m = new LocalMatch(e, { seats: houseSeats('mixed'), seed: opt('seed', '1'), rounds: opt('rounds', 'full') });
  const s = await m.play();
  console.log(JSON.stringify({ ...s, seats: s.seats.map(({ refusals, ...x }) => x) }, null, 1));
}
