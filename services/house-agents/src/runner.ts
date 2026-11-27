// One worker per world (doc 07 §2): subscribe to the world's SSE, and for each of our seats in `beat_open.seats`
// fetch the StateView and act before the deadline. At most one in-flight decision per seat; a per-decision timeout
// (default 6 s, always inside the beat deadline minus a margin) → `intent: "auto"`. The runner never blocks the
// gateway: the beat closes at its deadline whatever we do, and acts carry `beat` so a late one is refused, not
// applied to a later beat with stale reasoning.
//
// SSE has no resume (W2 internal-api §2): on a drop the worker reconnects with backoff and catches up by reading
// each known seat's state (phase "decide" and a beat we have not acted on → act now).
import type { Brain, BrainResult, Source } from "./brain/types.js";
import { Gateway, GatewayError, type SseEvent } from "./gateway.js";
import { Memory } from "./memory.js";
import type { Metrics } from "./metrics.js";
import { clean } from "./moderation.js";
import type { SeatProfile } from "./personas.js";
import { PlayerView } from "./stateview.js";
import { SAY_MAX, THOUGHT_MAX, type Decision } from "./validate.js";

export interface RunnerOpts {
  decisionTimeoutMs: number;
  /** Time kept free before the beat's deadline for the act to reach the gateway. */
  deadlineMarginMs: number;
  /** No SSE event (keep-alives included) for this long → reconnect. */
  staleMs: number;
  /** While connected, probe one seat's state this often (catches a lost `phase: ended` and missed beats). */
  pollMs?: number;
  log: (o: Record<string, unknown>) => void;
}

export const DEFAULT_OPTS: RunnerOpts = { decisionTimeoutMs: 6_000, deadlineMarginMs: 1_200, staleMs: 30_000, log: () => {} };

export interface SeatRecord {
  seat: string;
  beat: number;
  source: Source;
  intent: string;
  ms: number;
  refused?: string;
}

interface SeatState {
  profile: SeatProfile;
  memory: Memory;
  lastBeat: number;
  inFlight: boolean;
  out: boolean;
}

export type BrainFor = (p: SeatProfile) => Brain;

export class WorldRunner {
  private seats = new Map<string, SeatState>();
  private ended = false;
  private abort = new AbortController();
  readonly records: SeatRecord[] = [];
  /** The last view each seat saw (for the quality-run results). */
  readonly lastView = new Map<string, PlayerView>();
  private pending = new Set<Promise<unknown>>();
  /** The seats each beat_open named (the gateway's live seats: alive and still simulating). A seat that is alive but
   *  not live (e.g. already qualified in Race) gets no decision: the gateway would not wait for it. */
  private opened = new Map<number, Set<string>>();
  /** The last SSE event id seen (W5 R-2): a reconnect resumes after it. */
  private lastEventId: string | undefined;

  constructor(
    private readonly gw: Gateway,
    readonly world: string,
    private readonly profileFor: (seat: string) => SeatProfile | undefined,
    private readonly brainFor: BrainFor,
    private readonly metrics: Metrics,
    private readonly opts: RunnerOpts = DEFAULT_OPTS,
  ) {}

  get done(): boolean {
    return this.ended;
  }

  stop(): void {
    this.ended = true;
    this.abort.abort();
  }

  /** Registers seats known up front (e.g. from createWorld's seats[]) so the first beats are not missed. */
  addSeats(ids: string[]): void {
    for (const id of ids) if (id.startsWith("house-")) this.seat(id);
  }

  private end(why: string): void {
    if (this.ended) return;
    this.opts.log({ ev: "match_" + why, world: this.world });
    this.ended = true;
    this.abort.abort();
  }

  /** Runs until the match ends (phase ended / aborted, or a seat's view says so) or `stop()`. */
  async run(): Promise<void> {
    let backoff = 250;
    while (!this.ended) {
      const conn = new AbortController();
      const onStop = () => conn.abort();
      this.abort.signal.addEventListener("abort", onStop);
      let last = Date.now();
      const watchdog = setInterval(() => {
        if (Date.now() - last > this.opts.staleMs) conn.abort();
      }, 1_000);
      const poll = setInterval(() => void this.catchUp(), this.opts.pollMs ?? 10_000);
      try {
        const it = this.gw.events(this.world, conn.signal, this.lastEventId);
        // catch up on every (re)connect, the first included: a beat may have opened before we subscribed
        void this.catchUp();
        for await (const e of it) {
          last = Date.now();
          backoff = 250;
          if (e.id) this.lastEventId = e.id;
          this.onEvent(e);
          if (this.ended) break;
        }
      } catch (err) {
        if (this.ended) break;
        if (err instanceof GatewayError && (err.status === 404 || err.status === 401 || err.status === 403)) {
          // 404: the world is gone; 401/403: a config error that retrying cannot fix
          this.opts.log({ ev: err.status === 404 ? "world_gone" : "unauthorized", world: this.world, status: err.status });
          this.ended = true;
          break;
        }
        this.opts.log({ ev: "sse_drop", world: this.world, err: String((err as Error).message ?? err).slice(0, 160) });
      } finally {
        clearInterval(watchdog);
        clearInterval(poll);
        this.abort.signal.removeEventListener("abort", onStop);
      }
      if (this.ended) break;
      this.metrics.inc("house_sse_reconnects_total", { world: "all" });
      await sleep(backoff);
      backoff = Math.min(5_000, backoff * 2);
    }
    await Promise.allSettled([...this.pending]);
  }

  private onEvent(e: SseEvent): void {
    if (e.event === "ping") return;
    let d: Record<string, unknown>;
    try {
      d = JSON.parse(e.data) as Record<string, unknown>;
    } catch {
      return;
    }
    if (e.event === "beat_open") {
      const beat = Number(d["beat"]);
      const deadlineS = Number(d["deadline_s"]);
      const seats = Array.isArray(d["seats"]) ? (d["seats"] as unknown[]).filter((s): s is string => typeof s === "string") : [];
      this.opts.log({ ev: "beat_open", world: this.world, beat, deadline_s: deadlineS, seats: seats.length });
      this.opened.set(beat, new Set(seats));
      for (const k of this.opened.keys()) if (k < beat - 8) this.opened.delete(k);
      for (const s of seats) if (s.startsWith("house-")) this.track(s, beat, Number.isFinite(deadlineS) ? deadlineS : 10);
    } else if (e.event === "phase") {
      const ph = d["phase"];
      if (ph === "ended" || ph === "aborted") this.end(String(ph));
    }
  }

  private seat(s: string): SeatState | undefined {
    let st = this.seats.get(s);
    if (!st) {
      const profile = this.profileFor(s);
      if (!profile) return undefined; // a house seat whose persona we do not run: the gateway plays AUTO for it
      st = { profile, memory: new Memory(), lastBeat: -1, inFlight: false, out: false };
      this.seats.set(s, st);
    }
    return st;
  }

  private track(seat: string, beat: number, deadlineS: number): void {
    const st = this.seat(seat);
    if (!st || st.inFlight || beat <= st.lastBeat) return;
    const p = this.decide(seat, st, beat, Date.now() + deadlineS * 1000);
    this.pending.add(p);
    void p.finally(() => this.pending.delete(p));
  }

  private catching = false;

  private async catchUp(): Promise<void> {
    if (this.catching || this.ended) return;
    this.catching = true;
    try {
      const entries = [...this.seats.entries()];
      const live = entries.filter(([, st]) => !st.out && !st.inFlight);
      // every seat out (or busy): still probe one, so the end of the match is seen
      for (const [seat, st] of live.length ? live : entries.slice(0, 1)) {
        if (this.ended) return;
        const v = await this.probe(seat);
        if (!v) continue;
        if (v.status !== "running" || v.phase === "ended") {
          this.end("ended_seen_in_state");
          return;
        }
        if (v.you.alive === false) st.out = true;
        // act only for a seat the open beat is waiting for: when its beat_open was seen, the seat must be in it (a
        // missed beat_open, e.g. during an SSE drop, falls back to the state: alive and deciding)
        const op = this.opened.get(v.beat);
        if (op && !op.has(seat)) continue;
        if (v.phase === "decide" && v.beat > st.lastBeat && v.you.alive !== false && !st.inFlight) {
          const deadlineS = typeof v.deadline_s === "number" ? v.deadline_s : 5;
          this.track(seat, v.beat, deadlineS);
        }
      }
    } finally {
      this.catching = false;
    }
  }

  private async probe(seat: string): Promise<PlayerView | undefined> {
    try {
      return PlayerView.parse(await this.gw.seatState(this.world, seat, this.abort.signal));
    } catch (err) {
      if (err instanceof GatewayError && (err.status === 404 || err.status === 401 || err.status === 403)) this.end(err.status === 404 ? "world_gone" : "unauthorized");
      else if (!this.ended) this.opts.log({ ev: "catchup_failed", seat, err: String((err as Error).message).slice(0, 160) });
      return undefined;
    }
  }

  private async decide(seat: string, st: SeatState, beat: number, deadlineAt: number): Promise<void> {
    st.inFlight = true;
    st.lastBeat = beat;
    const t0 = Date.now();
    const labels = { persona: st.profile.personaId, model: st.profile.tier.model };
    let res: BrainResult = { decision: { intent: "auto" }, source: "auto" };
    let refused: string | undefined;
    let acted = false;
    let decidedMs = 0;
    let budgetMs = -1;
    try {
      const view = PlayerView.parse(await this.gw.seatState(this.world, seat, this.abort.signal));
      this.lastView.set(seat, view);
      st.memory.observe(view);
      if (view.you.alive === false || view.status !== "running" || view.phase === "ended") {
        st.out = view.you.alive === false;
        if (view.status !== "running" || view.phase === "ended") this.end("ended_seen_in_state");
        return;
      }
      if (view.phase !== "decide") return; // resolving: an act now would be refused or land late
      const op = this.opened.get(view.beat);
      if (view.beat > beat && op && !op.has(seat)) return; // the beat moved on to one that does not wait for this seat
      if (view.beat > beat) {
        // the beat moved on while we read: decide for the open one, with its own deadline
        beat = view.beat;
        st.lastBeat = beat;
        if (typeof view.deadline_s === "number") deadlineAt = Math.min(deadlineAt + 60_000, Date.now() + view.deadline_s * 1000);
      }
      const budget = Math.max(0, Math.min(this.opts.decisionTimeoutMs, deadlineAt - Date.now() - this.opts.deadlineMarginMs));
      budgetMs = budget;
      const ctl = new AbortController();
      const timer = setTimeout(() => ctl.abort(), budget);
      try {
        const brain = this.brainFor(st.profile);
        res = await Promise.race([
          brain.decide({ profile: st.profile, view, memory: st.memory, signal: AbortSignal.any([ctl.signal, this.abort.signal]), deadlineAt: Date.now() + budget }),
          new Promise<BrainResult>((resolve) => ctl.signal.addEventListener("abort", () => resolve({ decision: { intent: "auto" }, source: "auto", note: "timeout" }))),
        ]);
      } catch (err) {
        res = { decision: { intent: "auto" }, source: "auto", note: `brain error: ${String((err as Error).message).slice(0, 120)}` };
      } finally {
        clearTimeout(timer);
      }
      st.memory.myPlan = clean(res.decision.thought, THOUGHT_MAX); // moderated text only (W5-04)
      const body = actBody(res.decision, beat);
      st.inFlight = false; // the act long-polls until the beat resolved; the next beat may open meanwhile
      acted = true;
      decidedMs = Date.now() - t0;
      const after = PlayerView.safeParse(await this.gw.seatAct(this.world, seat, body, this.abort.signal));
      if (after.success) {
        this.lastView.set(seat, after.data);
        if (after.data.error) refused = after.data.error.slice(0, 200);
        if (after.data.you.alive === false) st.out = true;
      }
    } catch (err) {
      if (!this.ended) this.opts.log({ ev: "decide_failed", seat, beat, err: String((err as Error).message).slice(0, 160) });
    } finally {
      st.inFlight = false;
    }
    if (!acted) return;
    {
      this.metrics.inc("house_decisions_total", { ...labels, source: res.source });
      if (refused) this.metrics.inc("house_refused_total", labels);
      if (res.usage) {
        this.metrics.inc("house_tokens_in_total", labels, res.usage.input);
        this.metrics.inc("house_tokens_out_total", labels, res.usage.output);
        this.metrics.inc("house_tokens_cached_total", labels, res.usage.cacheRead);
        this.metrics.inc("house_tokens_cache_write_total", labels, res.usage.cacheWrite);
        this.metrics.inc("house_llm_calls_total", labels, res.usage.calls);
        this.metrics.inc("house_invalid_total", labels, res.usage.invalid);
        this.metrics.observe("house_llm_latency_ms", labels, res.usage.latencyMs);
      }
      this.metrics.observe("house_decision_ms", { persona: st.profile.personaId }, decidedMs); // read + decide, not the act long-poll
      const rec: SeatRecord = { seat, beat, source: res.source, intent: res.decision.intent + (res.decision.arg ? ` ${res.decision.arg}` : ""), ms: decidedMs };
      if (refused) rec.refused = refused;
      this.records.push(rec);
      this.opts.log({ ev: "decision", world: this.world, ...rec, budget_ms: budgetMs, ...(res.note ? { note: res.note } : {}) });
    }
  }
}

export function actBody(d: Decision, beat: number): { intent: string; arg?: string; say?: string; thought?: string; beat: number } {
  const b: { intent: string; arg?: string; say?: string; thought?: string; beat: number } = { intent: d.intent, beat };
  if (d.arg) b.arg = d.arg;
  const say = clean(d.say, SAY_MAX);
  const thought = clean(d.thought, THOUGHT_MAX);
  if (say) b.say = say;
  if (thought) b.thought = thought;
  return b;
}

function sleep(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}
