// Playback model of the 2D spectator (doc 08 §4). Pure: no DOM, no timers; every call takes `now` (ms).
//
// The gateway sends a beat's frames as one BURST (30–120 frames within milliseconds) once the beat resolved, then
// nothing during the next decision window (~10 s). This module paces them at 30 ticks/s, trails the live point,
// speeds up when more than a beat behind and jumps when far behind (a background tab: rendering may stop, the socket
// and this buffer keep going; on return the clock jumps near live). It never simulates: positions are interpolated
// between received frames only.
//
// Ordering: by arrival (the gateway's ring order), dedupe by beat+tick. Rounds ("epochs") are opened by round_start
// only. A snapshot whose map differs from the round on screen (a fresh connect, a resume across a round boundary)
// does NOT name the replayed frames' map: the gateway sends the snapshot (current map), then the ring's older beats,
// which may still be the previous round, then round_start. Frames and events in that window are held in limbo
// (epoch LIMBO, no map art, the clock waits ≤ settleMs) until the evidence arrives: a round_start (limbo = the
// previous round) or a frame of the snapshot's beat / the settle timeout (no round_start in the ring: limbo = the
// snapshot's round).
import { type Frame, type GameEvent, type Market, type Msg, type PRow, type Seat, type Thought, MOTOR, NO_ACTOR, b64bytes, worldPlayers } from './frames.ts';
import { CLAIMS, isMockTx } from './wording.ts';

export const TPS = 30;
/** epoch of frames / events whose round is not known yet (see the header) */
export const LIMBO = -1;

export interface PFrame extends Frame { epoch: number; /** p rows replaced from a reload's World */ corrected?: boolean }
export interface Row { slot: number; x: number; y: number; z: number; yaw: number; motor: number; state: number }
export interface Sample { frame: PFrame; next: PFrame | null; t: number; beat: number; tick: number; epoch: number; rows: Row[] }

export type VerifyState = 'ok' | 'unverified' | null;
export interface BeatChain { beat: number; commits: Set<number>; reveals: Set<number>; advanceTx: string | null; verify: VerifyState; corrected: boolean; pending: boolean; frames: number }
export interface TEvent extends GameEvent { epoch: number; fired: boolean; /** fired during normal play (not skipped by a jump) */ shown: boolean; firedAt: number }
export interface Decide { beat: number; phase: string; deadlineAt: number; total: number; thoughts: Thought[]; at: number }
export interface Epoch { mapKey: number; ended: boolean }
/** The newest canonical World the stream carried (snapshot, reload, and v1.1 round_start / beat): the 2D board poses
 *  hazards from it while it is for the map on screen. */
export interface HeldWorld { bytes: Uint8Array; mapKey: number; tick: number; from: 'snapshot' | 'reload' | 'round_start' | 'beat' }

export interface PlaybackOpts {
  /** beats of frames kept (the gateway keeps 10) */ maxBeats: number;
  /** frames to have buffered before leaving a stall */ bufferFrames: number;
  /** …or this long since the first frame after a stall */ bufferMs: number;
  /** behind by more than this many frames (or ≥ 2 whole beats queued) → play faster */ catchUpFrames: number;
  /** behind by more than this → jump to the start of the newest beat */ jumpFrames: number;
  maxSpeed: number;
  /** after a snapshot naming another map: how long to wait for a round_start in the ring before trusting it */ settleMs: number;
}
export const DEFAULTS: PlaybackOpts = { maxBeats: 10, bufferFrames: 4, bufferMs: 150, catchUpFrames: 240, jumpFrames: 900, maxSpeed: 3, settleMs: 300 };

/** Shortest-path yaw interpolation in yaw256 units (wraps at 256). */
export function lerpYaw(a: number, b: number, t: number): number {
  const d = ((((b - a) % 256) + 384) % 256) - 128;
  return (((a + d * t) % 256) + 256) % 256;
}
/** Interpolates two frames' rows (mm); a slot missing in `b`, a jump > 4 m (respawn) or a non-adjacent tick snaps. */
export function interpolate(a: PFrame, b: PFrame | null, t: number): Row[] {
  const adj = !!b && b.epoch === a.epoch && b.tick === a.tick + 1;
  const bm = new Map<number, PRow>();
  if (adj) for (const r of b!.p) bm.set(r[0], r);
  return a.p.map((r) => {
    const n = bm.get(r[0]);
    const row: Row = { slot: r[0], x: r[1], y: r[2], z: r[3], yaw: r[4], motor: r[5], state: r[6] };
    if (!n || t <= 0) return row;
    if (Math.abs(n[1] - r[1]) + Math.abs(n[3] - r[3]) > 4000 || (n[5] & MOTOR.RESPAWNING) !== (r[5] & MOTOR.RESPAWNING)) return t < 0.5 ? row : { slot: n[0], x: n[1], y: n[2], z: n[3], yaw: n[4], motor: n[5], state: n[6] };
    return { slot: r[0], x: r[1] + (n[1] - r[1]) * t, y: r[2] + (n[2] - r[2]) * t, z: r[3] + (n[3] - r[3]) * t, yaw: lerpYaw(r[4], n[4], t), motor: t < 0.5 ? r[5] : n[5], state: t < 0.5 ? r[6] : n[6] };
  });
}

export class Playback {
  o: PlaybackOpts;
  frames: PFrame[] = [];
  /** playhead: a float index into `frames` */
  pos = 0;
  speed = 1;
  private seen = new Set<string>();
  private evictedBelow = -1; // frames of beats below this were evicted: never re-add them (a resume re-sends them)
  private stalled = true;
  private stallSince = -1;
  private last = -1;
  private catching = false;
  /** jumps made (far behind / tab back) */ jumps = 0;

  world: string | null = null;
  match: string | null = null;
  format = '';
  rounds = '';
  seats: Seat[] = [];
  snapshotRound = 0;
  snapshotMap = -1;
  /** a snapshot named another map: frames / events wait in limbo for the evidence (see the header) */
  private pending: { mapKey: number; beat: number; since: number } | null = null;
  /** reloads applied (beat:tick:hash): a resume re-sends them */ private reloads = new Set<string>();
  /** per reloaded beat, the reload tick: a replayed preview frame of that beat after it is never re-added */ private cut = new Map<number, number>();
  epochs: Epoch[] = [];
  epoch = -1;
  held: HeldWorld | null = null;
  chain = new Map<number, BeatChain>();
  liveBeat = -1;
  settle: { tx: string | null } | null = null;
  aborted = false;
  decide: Decide | null = null;
  events: TEvent[] = [];
  private evKeys = new Set<string>();
  /** fired events not yet taken by the view */ private popq: TEvent[] = [];
  champion: { slot: number | null } | null = null;
  odds: Record<string, number> | null = null;
  focus: number | null = null;
  highlight: string | null = null;
  says: { slot: number | null; id: string | null; text: string; at: number }[] = [];
  chaos: { at: number; a: number | null; b: number | null; name: string | null; buyer: string | null } | null = null;
  /** v1.1: Markets by k (last message of each) */ markets = new Map<number, Market>();
  /** v1.1: Chaos Drop purchases by index (the banner names the buyer when the drop lands) */ purchases = new Map<number, { name: string; buyer: string | null; at: number }>();
  /** v1.1: the Crown moment (settled, then the vault Crown) */ crown: { stage: string; champion: number | null; name: string | null; tx: string | null; at: number } | null = null;
  /** per epoch: stars (star events), finish order (finish events), max height seen (mm) */
  stats = new Map<number, { stars: number[]; places: number[]; height: number[]; next: number }>();
  /** counts for tests / diagnostics */ dupes = 0; invalid = 0; unknown = 0; dropped = 0;

  constructor(o: Partial<PlaybackOpts> = {}) { this.o = { ...DEFAULTS, ...o }; }

  // ------------------------------------------------------------------ ingest
  ingest(m: Msg, now: number): void {
    switch (m.t) {
      case 'snapshot': return this.onSnapshot(m, now);
      case 'frame': return this.onFrame(m, now);
      case 'event': return this.onEvent(m);
      case 'beat':
        this.decide = { beat: m.beat, phase: m.phase, deadlineAt: now + m.deadline_s * 1000, total: Math.max(m.deadline_s, 0.001), thoughts: m.thoughts, at: now };
        if (m.world_bytes) this.hold(m.world_bytes, 'beat');
        return;
      case 'chain': return this.onChain(m);
      case 'verify': { const c = this.beatChain(m.beat); if (!c.corrected) c.verify = m.ok ? 'ok' : m.unverified ? 'unverified' : c.verify; return; }
      case 'reload': return this.onReload(m.beat, m.tick, m.world_bytes, m.hash);
      case 'caster': if (m.focus != null) this.focus = m.focus; if (m.highlight != null) this.highlight = m.highlight; return;
      case 'market': return this.onMarket(m);
      case 'chaos': if (m.index != null) this.purchases.set(m.index, { name: m.name, buyer: m.buyer, at: now }); return;
      case 'crown':
        // the vault stage follows settled: keep the champion named by either
        this.crown = { stage: m.stage, champion: m.champion ?? this.crown?.champion ?? null, name: m.name ?? this.crown?.name ?? null, tx: m.tx || this.crown?.tx || null, at: now };
        return;
      case 'say': this.says.push({ slot: m.slot, id: m.id, text: m.text, at: now }); if (this.says.length > 2) this.says.splice(0, this.says.length - 2); return;
      case 'invalid': this.invalid++; return;
      case 'unknown': this.unknown++; return;
    }
  }

  private onSnapshot(s: Extract<Msg, { t: 'snapshot' }>, now: number) {
    if (this.world != null && s.world !== this.world) this.reset();
    this.world = s.world; this.match = s.match; this.format = s.format; this.rounds = s.rounds;
    this.seats = s.seats; this.snapshotRound = s.round; this.snapshotMap = s.map_key;
    // never label frames from the snapshot's map alone: the ring that follows may still be the previous round
    if (this.epoch < 0 || this.curEpoch().mapKey !== s.map_key) this.pending = { mapKey: s.map_key, beat: s.beat, since: now };
    if (s.world_bytes) {
      const b = b64bytes(s.world_bytes), wp = worldPlayers(b);
      if (wp) this.held = { bytes: b, mapKey: wp.mapKey, tick: wp.tick, from: 'snapshot' };
    }
  }
  /** v1.1: keeps a World the stream carried (round_start / beat) when it decodes. */
  private hold(b64: string, from: HeldWorld['from']) {
    let b: Uint8Array;
    try { b = b64bytes(b64); } catch { return; }
    const wp = worldPlayers(b);
    if (wp) this.held = { bytes: b, mapKey: wp.mapKey, tick: wp.tick, from };
  }
  /** v1 `market` (odds only) → the odds; v1.1 → kept per Market, the odds bar shows Champion's (FinalWinner's when
   *  Champion has none). */
  private onMarket(m: Market) {
    if (m.k == null) { this.odds = m.odds; return; }
    this.markets.set(m.k, m);
    const has = (k: number) => { const x = this.markets.get(k); return x && Object.keys(x.odds).length ? x.odds : null; };
    this.odds = has(0) ?? has(1) ?? this.odds;
  }
  private reset() {
    const o = this.o;
    Object.assign(this, new Playback(o));
  }
  private openEpoch(mapKey: number) { this.epochs.push({ mapKey, ended: false }); this.epoch = this.epochs.length - 1; }
  /** The epoch new frames / events go to (LIMBO while a snapshot's map is unconfirmed). */
  private target(): number { if (this.pending) return LIMBO; if (this.epoch < 0) this.openEpoch(-1); return this.epoch; }
  /** The map before `mk` by the format's round order (league: lobby → 0 → 1 → 2 → 3; Final-only: lobby → 3); −1 unknown. */
  private prevMap(mk: number): number {
    if (this.rounds === 'final_only') return 254;
    if (this.rounds === 'full') return mk === 0 ? 254 : mk >= 1 && mk <= 3 ? mk - 1 : -1;
    return -1;
  }
  private used(ep: number): boolean { return this.frames.some((f) => f.epoch === ep) || this.events.some((e) => e.epoch === ep); }
  /** Ends limbo. `rs` = the map of a round_start that just arrived (limbo was the round before it), or null (no
   *  round_start came: limbo is the snapshot's round). */
  private resolve(rs: number | null) {
    const p = this.pending;
    if (!p) return;
    this.pending = null;
    if (rs != null) { if (this.epoch < 0) this.openEpoch(this.prevMap(rs)); }
    else if (this.epoch < 0 || this.curEpoch().mapKey !== p.mapKey) this.openEpoch(p.mapKey);
    for (const f of this.frames) if (f.epoch === LIMBO) f.epoch = this.epoch;
    for (const e of this.events) if (e.epoch === LIMBO) e.epoch = this.epoch;
  }
  private curEpoch(): Epoch { return this.epochs[this.epoch]; }
  beatChain(b: number): BeatChain {
    let c = this.chain.get(b);
    if (!c) {
      c = { beat: b, commits: new Set(), reveals: new Set(), advanceTx: null, verify: null, corrected: false, pending: false, frames: 0 };
      this.chain.set(b, c);
      if (this.chain.size > 40) { const k = Math.min(...this.chain.keys()); this.chain.delete(k); }
    }
    return c;
  }

  private onFrame(f: Frame, now: number) {
    const key = `${f.beat}:${f.tick}`;
    const cut = this.cut.get(f.beat);
    if (this.seen.has(key) || f.beat < this.evictedBelow || (cut != null && f.tick > cut)) { this.dupes++; return; }
    // a frame of the snapshot's beat (or later): no round_start is coming before it, limbo is the snapshot's round
    if (this.pending && f.beat >= this.pending.beat) this.resolve(null);
    this.seen.add(key);
    const pf: PFrame = { ...f, epoch: this.target() };
    // arrival order; a late frame of an older beat (never seen) goes before the newer beats' frames
    let j = this.frames.length;
    while (j > 0 && (this.frames[j - 1].beat > f.beat || (this.frames[j - 1].beat === f.beat && this.frames[j - 1].tick > f.tick))) j--;
    this.frames.splice(j, 0, pf);
    if (j <= Math.floor(this.pos) && this.frames.length > 1) this.pos++;
    const c = this.beatChain(f.beat);
    c.frames++;
    if (f.pending) c.pending = true;
    if (this.stalled && this.stallSince < 0) this.stallSince = now;
    this.evict();
  }
  private evict() {
    const beats = [...new Set(this.frames.map((f) => f.beat))].sort((a, b) => a - b);
    if (beats.length <= this.o.maxBeats) return;
    const cut = beats[beats.length - this.o.maxBeats];
    const n = this.frames.findIndex((f) => f.beat >= cut);
    if (n <= 0) return;
    this.frames.splice(0, n);
    this.pos = Math.max(0, this.pos - n);
    this.evictedBelow = Math.max(this.evictedBelow, cut);
    if (this.seen.size > 20000) this.seen = new Set(this.frames.map((f) => `${f.beat}:${f.tick}`));
  }

  private onEvent(e: GameEvent) {
    // keys independent of the epoch: frame ticks are global (monotonic across rounds); round_start's tick is a
    // constant 0, so it is keyed by its map (each map is played once per match)
    const key = e.kind === 'round_start' ? `round_start:${e.map_key}` : `${e.kind}:${e.tick}:${e.a}:${e.b}`;
    if (this.evKeys.has(key)) { this.dupes++; return; }
    this.evKeys.add(key);
    if (e.kind === 'round_start') {
      const mk = e.map_key ?? -1;
      if (this.pending) this.resolve(mk); // everything in limbo was the previous round
      const cur = this.epoch >= 0 ? this.curEpoch() : null;
      if (cur && !this.used(this.epoch) && (cur.mapKey === mk || cur.mapKey === -1)) cur.mapKey = mk;
      else this.openEpoch(mk);
      if (e.world_bytes) this.hold(e.world_bytes, 'round_start'); // v1.1: this round's params, exact from its start
    }
    this.events.push({ ...e, epoch: this.target(), fired: false, shown: false, firedAt: -1 });
    if (this.events.length > 600) this.events.splice(0, this.events.length - 600);
  }

  private onChain(m: Extract<Msg, { t: 'chain' }>) {
    if (m.kind === 'settle') { this.settle = { tx: m.tx }; return; }
    if (m.kind === 'abort') { this.aborted = true; return; }
    if (m.beat == null) return; // crown or a future kind without a beat: nothing to show yet
    const c = this.beatChain(m.beat);
    if (m.kind === 'commit' && m.slot != null) c.commits.add(m.slot);
    else if (m.kind === 'reveal' && m.slot != null) c.reveals.add(m.slot);
    else if (m.kind === 'advance') c.advanceTx = m.tx;
    if (m.kind === 'commit' || m.kind === 'reveal' || m.kind === 'advance') this.liveBeat = Math.max(this.liveBeat, m.beat);
  }

  /** P0 (or resync): the chain wins. Drops the buffered frames of `beat` after `tick` (and any newer beat's frames
   *  that arrived before the reload), puts the chain World's players on the frame at `tick`, marks the beat. */
  onReload(beat: number, tick: number, worldB64: string, hash = '') {
    // idempotent: a resume (from_beat ≤ beat) re-sends the reload; re-running it would drop the newer beats' frames
    const rk = `${beat}:${tick}:${hash}`;
    if (this.reloads.has(rk)) { this.dupes++; return; }
    this.reloads.add(rk);
    this.cut.set(beat, tick);
    if (this.cut.size > 40) this.cut.delete(Math.min(...this.cut.keys()));
    const c = this.beatChain(beat);
    c.corrected = true; c.verify = null;
    const keep: PFrame[] = [];
    let removedBeforePos = 0;
    this.frames.forEach((f, i) => {
      const drop = (f.beat === beat && f.tick > tick) || f.beat > beat;
      if (drop) { this.seen.delete(`${f.beat}:${f.tick}`); this.dropped++; if (i <= this.pos) removedBeforePos++; }
      else keep.push(f);
    });
    this.frames = keep;
    let bytes: Uint8Array | null = null;
    try { bytes = b64bytes(worldB64); } catch { bytes = null; }
    const wp = bytes ? worldPlayers(bytes) : null;
    if (bytes && wp) {
      this.held = { bytes, mapKey: wp.mapKey, tick: wp.tick, from: 'reload' };
      const at = this.frames.findIndex((f) => f.beat === beat && f.tick === tick);
      if (at >= 0) this.frames[at] = { ...this.frames[at], p: wp.rows, corrected: true };
      else {
        const prev = this.frames[this.frames.length - 1];
        this.frames.push({ t: 'frame', tick, beat, pending: false, p: wp.rows, lids: prev?.lids ?? null, epoch: prev?.epoch ?? this.target(), corrected: true });
        this.seen.add(`${beat}:${tick}`);
      }
    }
    if (removedBeforePos) this.pos = Math.max(0, Math.min(this.pos, this.frames.length - 1));
    this.pos = Math.min(this.pos, Math.max(0, this.frames.length - 1));
  }

  // ------------------------------------------------------------------ clock
  /** Remaining frames between the playhead and the newest frame. */
  behind(): number { return Math.max(0, this.frames.length - 1 - this.pos); }
  /** Whole beats queued after the beat on screen. */
  beatsQueued(): number {
    const i = Math.floor(this.pos), cur = this.frames[i]?.beat;
    if (cur == null) return 0;
    const s = new Set<number>();
    for (let j = i + 1; j < this.frames.length; j++) if (this.frames[j].beat !== cur) s.add(this.frames[j].beat);
    return s.size;
  }
  /** Advances the playhead to wall time `now` (ms). Never gated on visibility: a long gap (hidden tab) jumps. */
  advance(now: number): void {
    const dt = this.last < 0 ? 0 : Math.max(0, (now - this.last) / 1000);
    this.last = now;
    if (this.pending) {
      if (now - this.pending.since < this.o.settleMs) return; // wait for the ring's round_start, if any
      this.resolve(null);
    }
    const n = this.frames.length;
    if (!n) return;
    let R = this.behind();
    // far behind (a background tab, a long reconnect): jump to the start of the newest beat
    if (R > this.o.jumpFrames || (dt > 1 && R > this.o.catchUpFrames)) {
      this.jumpTo(this.newestBeatStart(), now);
      R = this.behind();
    }
    if (this.stalled) {
      // at the live edge: wait for a few frames (or a short time) so a trickling network doesn't stutter
      if (R <= 0) { this.fire(now, false); return; }
      if (R < this.o.bufferFrames && (this.stallSince < 0 || now - this.stallSince < this.o.bufferMs)) { this.fire(now, false); return; }
      this.stalled = false; this.stallSince = -1;
      return this.fire(now, false); // start moving from the next call (dt measured from here)
    }
    const q = this.beatsQueued();
    if (!this.catching && (R > this.o.catchUpFrames || q >= 2)) this.catching = true;
    else if (this.catching && R < this.o.catchUpFrames / 2 && q < 2) this.catching = false;
    this.speed = this.catching ? Math.min(this.o.maxSpeed, 1.5 + R / Math.max(1, this.o.catchUpFrames)) : 1;
    this.pos = Math.min(n - 1, this.pos + dt * TPS * this.speed);
    if (this.pos >= n - 1) { this.stalled = true; this.stallSince = -1; this.speed = 1; }
    this.fire(now, false);
  }
  private newestBeatStart(): number {
    const n = this.frames.length;
    if (!n) return 0;
    const b = this.frames[n - 1].beat;
    let i = n - 1;
    while (i > 0 && this.frames[i - 1].beat === b) i--;
    return i;
  }
  private jumpTo(i: number, now: number) {
    this.pos = Math.max(this.pos, i);
    this.jumps++;
    this.catching = false;
    this.stalled = false;
    this.fire(now, true);
  }
  /** Fires the events the playhead has passed (epoch, then tick within the epoch). */
  private fire(now: number, skipped: boolean) {
    const f = this.frames[Math.floor(this.pos)];
    if (!f || f.epoch === LIMBO) return;
    for (const e of this.events) {
      if (e.fired || e.epoch === LIMBO) continue;
      if (e.epoch < f.epoch || (e.epoch === f.epoch && (e.kind === 'round_start' || e.tick <= f.tick))) {
        e.fired = true; e.firedAt = now; e.shown = !skipped;
        this.apply(e);
        if (!skipped) this.popq.push(e);
      }
    }
  }
  private apply(e: TEvent) {
    const st = this.statsFor(e.epoch);
    const a = e.a != null && e.a !== NO_ACTOR && e.a < 12 ? e.a : null;
    if (e.kind === 'star' && a != null) st.stars[a]++;
    if (e.kind === 'finish' && a != null && !st.places[a]) st.places[a] = ++st.next;
    if (e.kind === 'round_end') { const ep = this.epochs[e.epoch]; if (ep) ep.ended = true; }
    if (e.kind === 'champion') this.champion = { slot: a };
    if (e.kind === 'chaos') {
      const p = e.index != null ? this.purchases.get(e.index) ?? null : null;
      this.chaos = { at: e.firedAt, a, b: e.b, name: e.name ?? p?.name ?? null, buyer: p?.buyer ?? null };
    }
  }
  statsFor(epoch: number) {
    let s = this.stats.get(epoch);
    if (!s) this.stats.set(epoch, (s = { stars: Array(12).fill(0), places: Array(12).fill(0), height: Array(12).fill(-1e9), next: 0 }));
    return s;
  }
  /** Fired events since the last call (for pops). */
  takePops(): TEvent[] { const q = this.popq; this.popq = []; return q; }

  // ------------------------------------------------------------------ view
  sample(): Sample | null {
    const n = this.frames.length;
    if (!n) return null;
    const i = Math.min(n - 1, Math.floor(this.pos)), a = this.frames[i], b = i + 1 < n ? this.frames[i + 1] : null;
    const t = Math.max(0, Math.min(1, this.pos - i));
    const rows = interpolate(a, b, t);
    const st = this.statsFor(a.epoch);
    for (const r of rows) if (r.y > st.height[r.slot]) st.height[r.slot] = r.y;
    return { frame: a, next: b, t, beat: a.beat, tick: a.tick, epoch: a.epoch, rows };
  }
  /** The map of a round epoch; −1 = unknown (limbo, or a round before any evidence): draw no map art. */
  mapKeyOf(epoch: number): number { return this.epochs[epoch]?.mapKey ?? -1; }
  epochEnded(epoch: number): boolean { return !!this.epochs[epoch]?.ended; }
  seat(slot: number): Seat | undefined { return this.seats.find((s) => s.slot === slot); }
  name(slot: number | null): string { if (slot == null) return ''; return this.seat(slot)?.name || `#${slot + 1}`; }

  /** The verification line of a beat on screen. */
  beatLabel(b: number): string {
    const st = this.beatState(b), c = this.chain.get(b);
    return st === 'corrected' ? CLAIMS.corrected(b) : st === 'ok' ? CLAIMS.verified(b, c?.advanceTx ?? null) : st === 'unverified' ? CLAIMS.unverified(b) : CLAIMS.pending(b);
  }
  /** The chain state of a beat (the view styles from this, never from the label's text). */
  beatState(b: number): 'corrected' | 'ok' | 'unverified' | 'pending' {
    const c = this.chain.get(b);
    return c?.corrected ? 'corrected' : c?.verify === 'ok' ? 'ok' : c?.verify === 'unverified' ? 'unverified' : 'pending';
  }
  /** Commit / reveal progress of the newest beat not on screen yet (null when there is nothing to say). */
  progressLabel(onScreen: number): string | null {
    const b = this.liveBeat;
    if (b < 0 || b <= onScreen) return null;
    const c = this.chain.get(b);
    if (!c) return null;
    if (c.reveals.size) return CLAIMS.revealed(b, c.reveals.size);
    if (c.commits.size) return CLAIMS.committed(b, c.commits.size);
    return null;
  }
  /** The decision window: seconds left while no frame of that beat arrived yet; null otherwise. */
  deciding(now: number): { beat: number; left: number; frac: number } | null {
    const d = this.decide;
    if (!d || d.phase !== 'decide' || this.aborted || this.champion) return null;
    if ((this.chain.get(d.beat)?.frames ?? 0) > 0) return null;
    const left = Math.max(0, (d.deadlineAt - now) / 1000);
    return { beat: d.beat, left, frac: Math.max(0, Math.min(1, left / d.total)) };
  }
}

/** A mock (`mock: true`) or a real (`mock: false`) tx anywhere on the stream (ticker, settle, crown). A mock tx: the
 *  run is a test, whatever ?chain= says; the cluster label needs a real one. */
export function txSeen(pb: Pick<Playback, 'settle' | 'crown' | 'chain'>, mock: boolean): boolean {
  const is = (tx: string | null | undefined) => !!tx && isMockTx(tx) === mock;
  if (is(pb.settle?.tx) || is(pb.crown?.tx)) return true;
  for (const c of pb.chain.values()) if (is(c.advanceTx)) return true;
  return false;
}
