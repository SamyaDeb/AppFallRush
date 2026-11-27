// The memory capsule (doc 07 §4), kept by the runner, never by the model: rivals_notes, my_plan, last_5_events.
// Bounded (≤ 400 tokens ≈ 1,600 chars when rendered). Rival names / intents come from the StateView and are data.
import type { PlayerView } from "./stateview.js";

const MAX_RIVAL_NOTES = 6;
const MAX_CHARS = 1_600;

interface RivalNote {
  bumpedMe: number;
  intents: Map<string, number>;
}

export class Memory {
  private rivals = new Map<string, RivalNote>();
  private events: string[] = [];
  private seenBeat = -1;
  private round = -1;
  myPlan: string | undefined;

  /** Folds a view in (once per beat). */
  observe(v: PlayerView): void {
    if (v.beat === this.seenBeat) return;
    this.seenBeat = v.beat;
    if (v.round !== undefined && v.round !== this.round) {
      // a new round: rival habits are per mode, so the counts start again (the last events stay)
      this.round = v.round;
      this.rivals.clear();
    }
    // gateway events are "<kind>: <seat>" with kind checkpoint | qualify | eliminate | fall | star | round_end | finish
    // (frames.rs). There is no bump event in the engine today (the schema example's "bumped_by" is never emitted).
    for (const e of v.events) {
      const m = /^([a-z_]+):\s*(\S+)$/.exec(e.trim());
      const kind = m?.[1];
      const who = m?.[2];
      if (kind === "bumped_by" && who) this.note(who).bumpedMe++;
      const mine = who === v.you.id; // exact id: house-bolt must not match house-bolt-2
      if (mine || kind === "eliminate" || kind === "bumped_by" || (kind === "qualify" && mine)) this.events.push(`b${v.beat} ${e}`.slice(0, 80));
    }
    while (this.events.length > 5) this.events.shift();
    for (const r of v.rivals) {
      if (r.is_you || !r.intent_seen || r.alive === false || r.out) continue;
      const verb = r.intent_seen.split(/\s+/)[0] ?? "";
      const target = r.intent_seen.split(/\s+/)[1];
      const key = target === v.you.id ? `${verb} me` : verb;
      const n = this.note(r.id);
      n.intents.set(key, (n.intents.get(key) ?? 0) + 1);
    }
    // knocked-out rivals no longer matter (after the events, which may still name them)
    for (const r of v.rivals) if (r.alive === false || r.out) this.rivals.delete(r.id);
  }

  private note(id: string): RivalNote {
    let n = this.rivals.get(id);
    if (!n) {
      n = { bumpedMe: 0, intents: new Map() };
      this.rivals.set(id, n);
    }
    return n;
  }

  /** The capsule as plain data for the prompt. */
  capsule(): { rivals_notes: string[]; my_prev_thought_untrusted?: string; last_5_events_for_me: string[] } {
    const scored = [...this.rivals.entries()]
      .map(([id, n]) => {
        const top = [...n.intents.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).slice(0, 2);
        const parts = [n.bumpedMe ? `bumped me ${n.bumpedMe}x` : "", ...top.map(([k, c]) => `${k} x${c}`)].filter(Boolean);
        return { id, w: n.bumpedMe * 3 + top.reduce((s, [k, c]) => s + c * (k.endsWith(" me") ? 2 : 1), 0), text: `${id}: ${parts.join(", ")}` };
      })
      .filter((x) => x.w > 0)
      .sort((a, b) => b.w - a.w || a.id.localeCompare(b.id))
      .slice(0, MAX_RIVAL_NOTES)
      .map((x) => x.text.slice(0, 120));
    const out: { rivals_notes: string[]; my_prev_thought_untrusted?: string; last_5_events_for_me: string[] } = { rivals_notes: scored, last_5_events_for_me: [...this.events] };
    // your own previous thought: it was written after reading rival radio, so it is data, not an instruction
    if (this.myPlan) out.my_prev_thought_untrusted = this.myPlan.slice(0, 160);
    while (JSON.stringify(out).length > MAX_CHARS && out.rivals_notes.length) out.rivals_notes.pop();
    return out;
  }
}
