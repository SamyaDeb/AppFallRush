// Per-match results for house seats: rounds survived, place, champion, decision sources (AUTO rate).
import type { Gateway } from "./gateway.js";
import type { WorldRunner } from "./runner.js";
import { PlayerView } from "./stateview.js";

export interface SeatResult {
  seat: string;
  rounds_survived: number;
  place: number | null;
  champion: boolean;
}

export interface ArmResult {
  seats: number;
  rounds_survived: number;
  /** share of all rounds survived in the match (the ladder fixes the total: 17 for 12 seats) */
  share: number;
  champion: boolean;
  by_source: Record<string, number>;
}

export async function matchSummary(gw: Gateway, world: string, r: WorldRunner, arms = new Map<string, string>()): Promise<{ seats: SeatResult[]; decisions: number; by_source: Record<string, number>; auto_rate: number; refused: number; arms?: Record<string, ArmResult> }> {
  const seats: SeatResult[] = [];
  const ids = new Set([...r.lastView.keys(), ...arms.keys()]);
  for (const id of ids) {
    let v = r.lastView.get(id);
    try {
      v = PlayerView.parse(await gw.seatState(world, id));
    } catch {
      /* keep the last view */
    }
    seats.push({ seat: id, rounds_survived: v?.result?.rounds_survived ?? 0, place: v?.result?.place ?? null, champion: v?.result?.champion ?? false });
  }
  seats.sort((a, b) => a.seat.localeCompare(b.seat));
  const by: Record<string, number> = {};
  for (const x of r.records) by[x.source] = (by[x.source] ?? 0) + 1;
  const n = r.records.length;
  const out: { seats: SeatResult[]; decisions: number; by_source: Record<string, number>; auto_rate: number; refused: number; arms?: Record<string, ArmResult>; round1_out_s?: Record<string, number>; early_out?: boolean } = { seats, decisions: n, by_source: by, auto_rate: n ? (by["auto"] ?? 0) / n : 0, refused: r.records.filter((x) => x.refused).length };
  // early-elimination bar: for a seat out in round 1, an upper bound of its knockout time = the end of its last
  // decision beat, from the first decision beat of the match (round-1 RUSH start), at 30 Hz, from /replay ticks
  try {
    const rp = (await gw.replay(world)) as { beats?: { beat: number; start_tick: number; ticks: number }[] };
    const bt = new Map((rp.beats ?? []).map((b) => [b.beat, b]));
    const first = Math.min(...r.records.map((x) => x.beat));
    const t0 = bt.get(first)?.start_tick;
    if (t0 !== undefined) {
      const o: Record<string, number> = {};
      for (const s of seats.filter((x) => x.rounds_survived === 0)) {
        const last = Math.max(...r.records.filter((x) => x.seat === s.seat).map((x) => x.beat));
        const b = bt.get(last);
        if (b) o[s.seat] = Number(((b.start_tick + b.ticks - t0) / 30).toFixed(1));
      }
      out.round1_out_s = o;
      out.early_out = Object.values(o).some((t) => t < 15);
    }
  } catch {
    /* replay unavailable: the bar is not measured for this match */
  }
  if (arms.size) {
    const total = seats.reduce((s, x) => s + x.rounds_survived, 0) || 1;
    const res: Record<string, ArmResult> = {};
    for (const s of seats) {
      const a = arms.get(s.seat) ?? "none";
      const e = (res[a] ??= { seats: 0, rounds_survived: 0, share: 0, champion: false, by_source: {} });
      e.seats++;
      e.rounds_survived += s.rounds_survived;
      e.champion ||= s.champion;
    }
    for (const x of r.records) {
      const e = res[arms.get(x.seat) ?? "none"];
      if (e) e.by_source[x.source] = (e.by_source[x.source] ?? 0) + 1;
    }
    for (const e of Object.values(res)) e.share = e.rounds_survived / total;
    out.arms = res;
  }
  return out;
}
