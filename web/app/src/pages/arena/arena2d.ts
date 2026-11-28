// The 2D spectator (doc 08 §7): the kill switch for the 3D view. Draws the frame stream with the web app's LiveBoard
// (lib/board.ts: map art, lids, hazards, players), fed through a read-only adapter instead of a stepped CoreWorld,
// plus the broadcast overlays (top strip, chain ticker, deciding chip, thoughts, pops, chaos banner, end card).
//
// Fidelity (no simulation in the browser):
//  - players, rules flags, lid states: from every frame (interpolated between frames);
//  - map art: /maps/<map>.board.json (Capsule Run, Goo Tower, Star Fountain), the lid grid (Lid Flip);
//  - moving hazards + sweepers: rush_core.wasm rc_hazards / rc_sweepers on the held World (snapshot / reload bytes)
//    with its tick patched to the frame's tick, ONLY when that World is for the map on screen; otherwise none;
//  - stars (Star Fountain score), finish places, tower height: from `star` / `finish` events and the frames.
import { LiveBoard, SHELL } from '../../lib/board.ts';
import { CoreWorld, type Hz } from '../../lib/core.ts';
import { MAP_FILES, MAP_NAMES, MOTOR, STATE, decodeLids, worldRound } from './frames.ts';
import { type Playback, type Row, type TEvent, txSeen } from './playback.ts';
import { CLAIMS, UI } from './wording.ts';
import type { Status } from './source.ts';

const INK = '#2A1250';
const BADGE: Record<string, string> = { BYTE: '#FF3EA5', HOUSE: '#7B2FF7', BOT: '#6b628a', CASTER: '#16A37F' };

/** The subset of CoreWorld that LiveBoard.draw reads, filled from frames (never stepped). */
class FrameWorld {
  private buf = new Uint8Array(2048);
  private bySlot: (Row | null)[] = Array(12).fill(null);
  lidPos: { x: number; z: number }[] | null = null;
  lidStates: number[] | null = null;
  hz: Hz[] = [];
  sw: ReturnType<CoreWorld['sweepers']> = [];
  fill(p: { tick: number; mapKey: number; phase: number; rushTick: number; qualifyCount: number; rows: Row[]; stars: number[]; places: number[]; height: number[] }) {
    const b = this.buf, d = new DataView(b.buffer);
    b.fill(0);
    b[0] = 2; d.setUint32(1, p.tick >>> 0, true); b[7] = p.mapKey >= 0 && p.mapKey < 256 ? p.mapKey : 254;
    b[1769] = p.phase; d.setUint32(1774, p.rushTick >>> 0, true); b[1787] = p.qualifyCount;
    this.bySlot = Array(12).fill(null);
    for (const r of p.rows) {
      if (r.slot < 0 || r.slot > 11) continue;
      this.bySlot[r.slot] = r;
      const o = 22 + r.slot * 115, rr = o + 46;
      d.setInt32(o, Math.round(r.x), true); d.setInt32(o + 4, Math.round(r.y), true); d.setInt32(o + 8, Math.round(r.z), true);
      b[o + 24] = Math.round(r.yaw) & 255; b[o + 25] = r.motor; b[o + 26] = r.motor & MOTOR.STUMBLING ? 1 : 0;
      b[o + 33] = 1 | (r.motor & MOTOR.BOT ? 2 : 0);
      b[rr] = r.state; b[rr + 10] = p.places[r.slot] ?? 0;
      d.setInt32(rr + 16, p.stars[r.slot] ?? 0, true);
      d.setInt32(rr + 24, Math.max(0, Math.round(p.height[r.slot] ?? 0)), true);
    }
  }
  bytes() { return this.buf; }
  player(i: number) {
    const r = this.bySlot[i];
    if (!r) return null;
    return { x: r.x, y: r.y, z: r.z, yaw: Math.round(r.yaw) & 255, stun: r.motor & MOTOR.STUMBLING ? 1 : 0, flags: 1 | (r.motor & MOTOR.BOT ? 2 : 0) };
  }
  lids() {
    const pos = this.lidPos, st = this.lidStates;
    if (!pos || !st || st.length < pos.length) return [];
    return pos.map((p, i) => ({ x: p.x, z: p.z, s: st[i] }));
  }
  hazards() { return this.hz; }
  sweepers() { return this.sw; }
}

/** Hazards from the held World (tick-patched), lid positions from the Lid Flip map. Loads rush_core.wasm lazily;
 *  any failure leaves the board without moving hazards. */
class HazardSource {
  private handles = new Map<string, CoreWorld | null>();
  private loading = new Set<string>();
  private lidPos: { x: number; z: number }[] | null = null;
  private lastKey = '';
  private cache: { hz: Hz[]; sw: ReturnType<CoreWorld['sweepers']> } = { hz: [], sw: [] };
  failed = false;
  private handle(name: string): CoreWorld | null {
    if (this.handles.has(name)) return this.handles.get(name)!;
    if (!this.loading.has(name) && !this.failed) {
      this.loading.add(name);
      CoreWorld.create(name).then((w) => { this.handles.set(name, w); if (name === 'CrumbleShelf') this.lidPos = w.lids().map((l) => ({ x: l.x, z: l.z })); })
        .catch(() => { this.handles.set(name, null); this.failed = true; });
    }
    return null;
  }
  lids(): { x: number; z: number }[] | null { if (!this.lidPos) this.handle('CrumbleShelf'); return this.lidPos; }
  at(mapKey: number, held: { bytes: Uint8Array; mapKey: number } | null, tick: number) {
    if (!held || held.mapKey !== mapKey || mapKey >= 4 || mapKey < 0) return { hz: [], sw: [] };
    const w = this.handle(MAP_FILES[mapKey]);
    if (!w) return { hz: [], sw: [] };
    const key = `${mapKey}:${tick}:${held.bytes.length}:${held.bytes[1]}${held.bytes[2]}`;
    if (key === this.lastKey) return this.cache;
    const b = held.bytes.slice();
    new DataView(b.buffer).setUint32(1, tick >>> 0, true);
    this.cache = w.set(b) ? { hz: w.hazards(), sw: w.sweepers() } : { hz: [], sw: [] };
    this.lastKey = key;
    return this.cache;
  }
}

interface Pop { e: TEvent; text: string; at: number }

export class Arena2D {
  private root: HTMLElement;
  private cv: HTMLCanvasElement;
  private board: LiveBoard;
  private fw = new FrameWorld();
  private hs = new HazardSource();
  private pops: Pop[] = [];
  private el: Record<string, HTMLElement> = {};
  private lastHtml: Record<string, string> = {};
  status: Status = 'connecting';
  constructor(root: HTMLElement) {
    this.root = root;
    root.classList.add('a2d');
    root.innerHTML = `
      <header class="strip">
        <div class="row1">
          <div class="round"><span id="a-round"></span><span class="beat" id="a-beat"></span></div>
          <div class="ticker" id="a-ticker"></div>
          <div class="odds" id="a-odds"></div>
          <div class="conn" id="a-conn"></div>
        </div>
        <div class="fine">${esc(CLAIMS.finePrint)} <span class="chainlbl" id="a-chainlbl"></span></div>
      </header>
      <main class="stage"><canvas id="a-cv" aria-label="match map"></canvas><div class="banner" id="a-banner" hidden></div><div class="endcard" id="a-end" hidden></div></main>
      <aside class="side"><div id="a-decide"></div><div id="a-thoughts"></div><div id="a-pops"></div><div id="a-radio"></div></aside>
      <div class="safe" aria-hidden="true"></div>`;
    for (const id of ['round', 'beat', 'ticker', 'odds', 'conn', 'banner', 'end', 'decide', 'thoughts', 'pops', 'radio', 'chainlbl']) this.el[id] = root.querySelector(`#a-${id}`) as HTMLElement;
    this.cv = root.querySelector('#a-cv') as HTMLCanvasElement;
    this.board = new LiveBoard(this.cv);
  }

  private html(id: string, h: string) { if (this.lastHtml[id] !== h) { this.lastHtml[id] = h; this.el[id].innerHTML = h; } }

  draw(pb: Playback, now: number) {
    const s = pb.sample();
    const onScreenBeat = s?.beat ?? -1;
    const epoch = s?.epoch ?? pb.epoch;
    const mapKey = pb.mapKeyOf(epoch);
    const roundNo = mapKey >= 0 && mapKey < 4 ? mapKey + 1 : 0;
    // ---- top strip
    this.html('round', esc(UI.roundCard(roundNo, MAP_NAMES[mapKey] ?? (pb.snapshotMap === mapKey ? '' : ''))));
    this.html('beat', s ? esc(UI.beat(onScreenBeat)) : '');
    // styled from the chain state, never from the text (a "revealed ✓" progress line is not a verification)
    const lines: { text: string; cls: string }[] = [];
    if (pb.aborted) lines.push({ text: CLAIMS.aborted, cls: 'st-aborted' });
    else if (pb.settle) lines.push({ text: CLAIMS.settled(pb.settle.tx), cls: 'st-settled' });
    if (s) lines.push({ text: pb.beatLabel(onScreenBeat), cls: `st-${pb.beatState(onScreenBeat)}` });
    const prog = pb.progressLabel(onScreenBeat);
    if (prog) lines.push({ text: prog, cls: 'st-progress' });
    this.html('ticker', lines.slice(0, 2).map((l, i) => `<div class="tk ${i ? 'sub' : ''} ${l.cls}">${esc(l.text)}</div>`).join(''));
    this.html('odds', pb.odds ? this.oddsBar(pb) : '');
    this.html('conn', this.status === 'open' ? '' : esc(this.status === 'reconnecting' ? UI.reconnecting : UI.connecting));
    this.html('chainlbl', esc(CLAIMS.chainLabel(txSeen(pb, true), txSeen(pb, false))));

    // ---- side panel
    const dec = pb.deciding(now);
    this.html('decide', dec ? decideChip(dec.left, dec.frac) : s && pb.behind() < 1 && !pb.champion && !pb.aborted ? `<div class="wait">${esc(UI.waiting)}</div>` : '');
    const th = pb.decide?.thoughts ?? [];
    this.html('thoughts', th.length ? `<div class="cap">${esc(UI.thoughts)}</div>` + th.slice(0, 4).map((t) => bubble(t.slot, pb.name(t.slot), pb.seat(t.slot)?.kind ?? '', t.text)).join('') : '');
    for (const e of pb.takePops()) {
      const agent = e.a != null && e.a < 12 && pb.seat(e.a)?.kind !== 'BOT';
      const text = e.kind === 'fall' ? UI.out : e.kind === 'qualify' ? UI.qualified : e.kind === 'eliminate' ? UI.eliminated
        : e.kind === 'near_miss' && agent ? UI.closeCall : e.kind === 'bump' && agent && e.b != null && e.b < 12 ? UI.bump : null;
      if (text && e.a != null && e.a < 12) this.pops.push({ e, text, at: now });
    }
    this.pops = this.pops.filter((p) => now - p.at < 7000).slice(-5);
    this.html('pops', this.pops.map((p) => `<div class="pop k-${p.e.kind}" style="--c:${SHELL[p.e.a!]};opacity:${Math.min(1, (7000 - (now - p.at)) / 1500).toFixed(2)}"><b>${esc(p.text)}</b> <span class="dot"></span>${esc(pb.name(p.e.a))}${p.e.kind === 'bump' && p.e.b != null ? ` → ${esc(pb.name(p.e.b))}` : ''}</div>`).join(''));
    const radio = pb.says.filter((r) => now - r.at < 12000).slice(-2);
    this.html('radio', radio.map((r) => bubble(r.slot ?? -1, r.slot != null ? pb.name(r.slot) : r.id ?? '', r.slot != null ? pb.seat(r.slot)?.kind ?? '' : '', r.text, 'radio')).join(''));

    // ---- banner (chaos) + end card
    const chaos = pb.chaos && now - pb.chaos.at < 4000 ? (pb.chaos.name || pb.chaos.buyer ? UI.chaosLanded(pb.chaos.name, pb.chaos.buyer) : UI.chaos(pb.chaos.a != null ? pb.name(pb.chaos.a) : null)) : '';
    this.el.banner.hidden = !chaos; this.html('banner', esc(chaos));
    const end = pb.champion ? `<div class="cap">${esc(UI.champion)}</div><div class="who">${pb.champion.slot != null ? `<span class="dot" style="--c:${SHELL[pb.champion.slot]}"></span>${esc(pb.name(pb.champion.slot))}` : esc(UI.matchOver)}</div>${crownLines(pb)}`
      : pb.aborted ? `<div class="who">${esc(CLAIMS.aborted)}</div>` : '';
    this.el.end.hidden = !end; this.html('end', end);

    // ---- board
    if (!s) return;
    const st = pb.statsFor(epoch);
    const wr = pb.held && pb.held.mapKey === mapKey ? worldRound(pb.held.bytes) : null;
    const ended = pb.epochEnded(epoch) && pb.events.some((e) => e.kind === 'round_end' && e.epoch === epoch && e.fired);
    const phase = ended ? 4 : wr && wr.rushTick > s.tick && wr.rushTick - s.tick < 30 * 15 ? 2 : 3;
    this.fw.fill({ tick: s.tick, mapKey, phase, rushTick: wr?.rushTick ?? 0, qualifyCount: wr?.qualifyCount ?? 0, rows: s.rows, stars: st.stars, places: st.places, height: st.height });
    if (s.frame.lids) { const pos = this.hs.lids(); this.fw.lidPos = pos; this.fw.lidStates = pos ? decodeLids(s.frame.lids, pos.length) : null; }
    else { this.fw.lidPos = null; this.fw.lidStates = null; }
    const h = this.hs.at(mapKey, pb.held, s.tick);
    this.fw.hz = h.hz; this.fw.sw = h.sw;
    let humans = 0;
    for (const seat of pb.seats) if (seat.kind === 'BYTE') humans |= 1 << seat.slot;
    this.board.draw(this.fw as unknown as CoreWorld, { humans });
    this.nameTags(pb, s.rows);
  }

  /** Names + badges under the board's tokens (LiveBoard keeps the drawn screen positions in `screen`). */
  private nameTags(pb: Playback, rows: Row[]) {
    const screen = (this.board as unknown as { screen?: ({ x: number; y: number } | null)[] }).screen;
    if (!Array.isArray(screen)) return;
    const g = this.cv.getContext('2d');
    if (!g) return;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const placed: [number, number, number, number][] = [];
    g.save();
    g.textAlign = 'left';
    for (const r of rows) {
      const p = screen[r.slot];
      // (LiveBoard also records the Capsule Run progress-rail dots at the left edge: no tags there)
      if (!p || r.state & (STATE.OUT | STATE.ELIMINATED) || p.x < 50 * dpr) continue;
      const seat = pb.seat(r.slot), name = (seat?.name || `#${r.slot + 1}`).slice(0, 16), kind = String(seat?.kind ?? (r.motor & MOTOR.BOT ? 'BOT' : ''));
      g.font = `${Math.round(10.5 * dpr)}px "Varela Round", system-ui, sans-serif`;
      const nw = g.measureText(name).width;
      g.font = `${Math.round(8.5 * dpr)}px "Lilita One", system-ui, sans-serif`;
      const bw = kind ? g.measureText(kind).width + 8 * dpr : 0;
      const w = nw + bw + (kind ? 14 : 10) * dpr, hgt = 16 * dpr;
      let x = p.x - w / 2, y = p.y + 15 * dpr;
      for (let k = 0; k < 4 && placed.some((q) => x < q[0] + q[2] && x + w > q[0] && y < q[1] + q[3] && y + hgt > q[1]); k++) y += hgt + 1 * dpr;
      placed.push([x, y, w, hgt]);
      g.fillStyle = 'rgba(255,255,255,.9)'; g.beginPath(); g.roundRect(x, y, w, hgt, 8 * dpr); g.fill();
      g.lineWidth = 1.5 * dpr; g.strokeStyle = SHELL[r.slot]; g.stroke();
      let cx = x + 5 * dpr;
      if (kind) {
        g.fillStyle = BADGE[kind] ?? INK; g.beginPath(); g.roundRect(cx, y + 3 * dpr, bw, hgt - 6 * dpr, 5 * dpr); g.fill();
        g.fillStyle = '#fff'; g.fillText(kind, cx + 4 * dpr, y + 11.2 * dpr);
        cx += bw + 4 * dpr;
      }
      g.font = `${Math.round(10.5 * dpr)}px "Varela Round", system-ui, sans-serif`;
      g.fillStyle = INK; g.fillText(name, cx, y + 11.8 * dpr);
    }
    g.restore();
  }

  private oddsBar(pb: Playback): string {
    const rows = Object.entries(pb.odds ?? {}).map(([id, o]) => ({ seat: pb.seats.find((s) => s.id === id), o })).filter((r) => r.seat && r.o > 0).sort((a, b) => a.o - b.o).slice(0, 4);
    if (!rows.length) return '';
    const tot = rows.reduce((s, r) => s + 1 / r.o, 0);
    return `<div class="cap" title="${esc(UI.oddsNote)}">${esc(UI.oddsCap)}</div><div class="bar">${rows.map((r) => `<span style="--c:${SHELL[r.seat!.slot]};flex:${(1 / r.o / tot).toFixed(3)}" title="${esc(r.seat!.name)}">${esc(r.seat!.name.split(' ')[0])} ${r.o.toFixed(1)}</span>`).join('')}</div>`;
  }
}

/** The end card's chain lines: settled (v1 `chain` settle, or v1.1 `crown` settled), then the vault Crown (v1.1). */
function crownLines(pb: Playback): string {
  const c = pb.crown;
  const lines: string[] = [];
  if (c?.stage === 'settled' || c?.stage === 'vault' || pb.settle) lines.push(`<div class="tx">${esc(CLAIMS.settled(pb.settle?.tx ?? (c?.stage === 'settled' ? c.tx : null)))}</div>`);
  if (c?.stage === 'vault') lines.push(`<div class="tx crown">${esc(CLAIMS.crownVault(c.tx))}</div>`);
  return lines.join('');
}

function decideChip(left: number, frac: number): string {
  const R = 15, C = 2 * Math.PI * R;
  return `<div class="decide"><svg viewBox="0 0 36 36" width="36" height="36" aria-hidden="true"><circle cx="18" cy="18" r="${R}" class="trk"/><circle cx="18" cy="18" r="${R}" class="arc" stroke-dasharray="${C.toFixed(2)}" stroke-dashoffset="${(C * (1 - frac)).toFixed(2)}"/></svg><span>${esc(CLAIMS.deciding(left.toFixed(1)))}</span></div>`;
}
function bubble(slot: number, name: string, kind: string, text: string, cls = 'thought'): string {
  const c = slot >= 0 && slot < 12 ? SHELL[slot] : '#999';
  return `<div class="bub ${cls}" style="--c:${c}"><div class="who"><span class="dot"></span>${esc(name)}${kind ? ` <i class="badge b-${esc(kind)}">${esc(kind)}</i>` : ''}</div><div class="txt">${esc(text.slice(0, 160))}</div></div>`;
}
export function esc(s: string): string { return s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!); }
