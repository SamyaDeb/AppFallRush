// An in-process fake of the gateway's internal API for runner tests: SSE events, seat state and act, with knobs for
// drops and a world that ends. It mimics the real routes and the act long-poll (returns at the beat's resolution).
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";

export interface FakeAct {
  seat: string;
  beat: number;
  body: Record<string, unknown>;
  at: number;
}

export function playerView(seat: string, beat: number, mode = "final", over: Partial<Record<string, unknown>> = {}): Record<string, unknown> {
  const rivals = ["house-bolt", "house-nell", "house-prof"].map((id, i) => ({ id, name: id, kind: "HOUSE", alive: true, out: false, qualified: false, is_you: id === seat, rank: i + 1, score: 0, distance_m: 2 + i }));
  const legal: Record<string, { name: string; arg_kind: string }[]> = {
    final: [
      { name: "auto", arg_kind: "none" },
      { name: "go_region", arg_kind: "region" },
      { name: "hold_ground", arg_kind: "none" },
      { name: "hunt", arg_kind: "rival" },
      { name: "take_shelf", arg_kind: "shelf" },
      { name: "bait", arg_kind: "rival" },
    ],
  };
  return {
    view: "player",
    status: "running",
    phase: "decide",
    format: "league",
    rounds: "final_only",
    round: 4,
    round_name: "Lid Flip (Final)",
    mode,
    beat,
    moves: beat,
    deadline_s: 8,
    applied_to_beat: null,
    you: { id: seat, name: seat, kind: "HOUSE", slot: 0, alive: true, qualified: false, intent: "auto", falls: 0, hits: 0 },
    rivals,
    round_facts: { final: { lit_now: [], lighting_next_beat: [], open: [], your_lid: 3, your_shelf: "lower", sweeper_next_lids: [], ring_retires_in_beats: null } },
    events: [],
    radio: [],
    plan: { sealed: false, revealed: null },
    onchain: { match: null, beat: null, last_tx: null },
    legal_intents: legal[mode] ?? [{ name: "auto", arg_kind: "none" }],
    result: { champion: false, rounds_survived: 3, place: null, crown_vault: null },
    error: null,
    ...over,
  };
}

export class FakeGateway {
  server: Server;
  url = "";
  token = ["test", "svc", "tok", "0123456789"].join("-");
  acts: FakeAct[] = [];
  beat = 0;
  seats = ["house-bolt", "house-nell", "house-prof"];
  private sse = new Set<ServerResponse>();
  private waiters: (() => void)[] = [];
  ended = false;
  /** false = the phase:ended SSE event is lost (the runner must see the end in a state read). */
  sendPhase = true;
  stateCalls = 0;

  constructor() {
    this.server = createServer((req, res) => void this.handle(req, res));
  }

  async start(): Promise<void> {
    await new Promise<void>((r) => this.server.listen(0, "127.0.0.1", r));
    this.url = `http://127.0.0.1:${(this.server.address() as AddressInfo).port}`;
  }

  async close(): Promise<void> {
    for (const s of this.sse) s.destroy();
    this.server.closeAllConnections();
    await new Promise<void>((r) => this.server.close(() => r()));
  }

  /** Opens a beat: SSE beat_open to every subscriber. */
  open(beat: number, deadline_s = 8, seats = this.seats): void {
    this.beat = beat;
    this.emit("beat_open", { event: "beat_open", beat, deadline_s, seats: [...seats, "byte-7a10"] });
  }

  resolve(beat: number): void {
    this.emit("beat_resolved", { event: "beat_resolved", beat });
    const w = this.waiters;
    this.waiters = [];
    for (const f of w) f();
  }

  end(): void {
    this.ended = true;
    if (this.sendPhase) this.emit("phase", { event: "phase", phase: "ended", round: 4 });
    this.resolve(this.beat);
  }

  /** Drops every SSE connection (the runner must reconnect and catch up). */
  dropSse(): void {
    for (const s of this.sse) s.destroy();
    this.sse.clear();
  }

  get subscribers(): number {
    return this.sse.size;
  }

  private emit(name: string, data: unknown): void {
    for (const s of this.sse) s.write(`event: ${name}\ndata: ${JSON.stringify(data)}\n\n`);
  }

  private async handle(req: IncomingMessage, res: ServerResponse): Promise<void> {
    if (req.headers.authorization !== `Bearer ${this.token}`) {
      res.writeHead(401).end(JSON.stringify({ error: "service token required" }));
      return;
    }
    const m = /^\/internal\/v1\/worlds\/([^/]+)(?:\/seats\/([^/]+)\/(state|act)|\/(events))$/.exec(req.url ?? "");
    if (!m) {
      res.writeHead(404).end(JSON.stringify({ error: "unknown" }));
      return;
    }
    const seat = m[2] ? decodeURIComponent(m[2]) : undefined;
    if (m[4] === "events") {
      res.writeHead(200, { "content-type": "text/event-stream" });
      res.write(": hello\n\n");
      this.sse.add(res);
      req.on("close", () => this.sse.delete(res));
      return;
    }
    if (!seat || !this.seats.includes(seat)) {
      res.writeHead(404).end(JSON.stringify({ error: "unknown house seat" }));
      return;
    }
    if (m[3] === "state") {
      this.stateCalls++;
      res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(playerView(seat, this.beat, "final", this.ended ? { status: "running", phase: "ended" } : {})));
      return;
    }
    const chunks: Buffer[] = [];
    for await (const c of req) chunks.push(c as Buffer);
    const body = JSON.parse(Buffer.concat(chunks).toString("utf8")) as Record<string, unknown>;
    const beat = typeof body["beat"] === "number" ? body["beat"] : this.beat;
    this.acts.push({ seat, beat, body, at: Date.now() });
    const err = beat < this.beat ? `beat ${beat} already closed; now deciding beat ${this.beat}` : null;
    if (!err && !this.ended) await new Promise<void>((r) => this.waiters.push(r));
    res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(playerView(seat, this.beat, "final", { error: err })));
  }
}
