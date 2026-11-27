// Client for the gateway's internal API (cp/c-gateway schema/internal-api.md §2, v1.1 world-scoped routes) and the
// public caster role (§1). The service token is sent only in the Authorization header and is never logged: errors
// carry the route and status, never request headers.

export interface SseEvent {
  event: string;
  data: string;
  /** The SSE `id:` (gateways with W5 R-2), for resuming with Last-Event-ID. */
  id?: string;
}

export class GatewayError extends Error {
  constructor(
    message: string,
    readonly status?: number,
  ) {
    super(message);
  }
}

export class Gateway {
  constructor(
    readonly baseUrl: string,
    private readonly serviceToken: string,
    private readonly fetchImpl: typeof fetch = fetch,
  ) {}

  private headers(json = false): Record<string, string> {
    const h: Record<string, string> = { authorization: `Bearer ${this.serviceToken}` };
    if (json) h["content-type"] = "application/json";
    return h;
  }

  private async json(method: string, path: string, body?: unknown, signal?: AbortSignal, timeoutMs = 15_000): Promise<unknown> {
    const t = AbortSignal.timeout(timeoutMs);
    const res = await this.fetchImpl(this.baseUrl + path, {
      method,
      headers: this.headers(body !== undefined),
      ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
      signal: signal ? AbortSignal.any([signal, t]) : t,
    });
    const text = await res.text();
    if (!res.ok) throw new GatewayError(`${method} ${path.replace(/\/seats\/[^/]+/, "/seats/<seat>")} -> ${res.status}: ${text.slice(0, 200)}`, res.status);
    try {
      return JSON.parse(text);
    } catch {
      throw new GatewayError(`${method} ${path.replace(/\/seats\/[^/]+/, "/seats/<seat>")} -> not JSON`, res.status);
    }
  }

  createWorld(body: { format?: string; rounds?: "full" | "final_only"; house?: string[]; seed?: string }): Promise<unknown> {
    // on the real chain a create runs the VRF deal + delegation through the bridge: allow 400 s (as R5's driver)
    return this.json("POST", "/internal/v1/worlds", body, undefined, 400_000);
  }

  seatState(world: string, seat: string, signal?: AbortSignal): Promise<unknown> {
    return this.json("GET", `/internal/v1/worlds/${encodeURIComponent(world)}/seats/${encodeURIComponent(seat)}/state`, undefined, signal);
  }

  /** Long-polls until that beat resolved (≤ 11 s on the gateway); returns the StateView. */
  seatAct(world: string, seat: string, body: { intent: string; arg?: string; say?: string; thought?: string; beat?: number }, signal?: AbortSignal): Promise<unknown> {
    return this.json("POST", `/internal/v1/worlds/${encodeURIComponent(world)}/seats/${encodeURIComponent(seat)}/act`, body, signal, 20_000);
  }

  /** `GET /healthz` (no auth): `{ok, worlds, stalled, chain}`; `chain` is "mock" or "bridge". */
  async health(): Promise<{ chain?: string }> {
    const res = await this.fetchImpl(`${this.baseUrl}/healthz`, { signal: AbortSignal.timeout(5_000) });
    return (await res.json()) as { chain?: string };
  }

  replay(world: string): Promise<unknown> {
    return this.json("GET", `/replay/${encodeURIComponent(world)}`);
  }

  worlds(): Promise<unknown> {
    return this.json("GET", "/v1/worlds");
  }

  /** SSE stream of `beat_open`, `beat_resolved`, `phase`. Comments (keep-alives) yield `{event: "ping"}`. */
  async *events(world: string, signal: AbortSignal, lastEventId?: string): AsyncGenerator<SseEvent> {
    const headers: Record<string, string> = { ...this.headers(), accept: "text/event-stream" };
    if (lastEventId) headers["last-event-id"] = lastEventId; // W5 R-2: the gateway replays what we missed
    const res = await this.fetchImpl(`${this.baseUrl}/internal/v1/worlds/${encodeURIComponent(world)}/events`, { headers, signal });
    if (!res.ok || !res.body) throw new GatewayError(`events -> ${res.status}`, res.status);
    yield* parseSse(res.body, signal);
  }

  // ---- the house caster on the internal route (W5 R-3/4/5: labelled HOUSE, narration line, yields to Byte)
  /** The house caster view, or undefined when this gateway has no internal caster route (404: an older gateway). */
  async houseCasterState(world: string): Promise<unknown | undefined> {
    try {
      return await this.json("GET", `/internal/v1/worlds/${encodeURIComponent(world)}/caster/state`);
    } catch (e) {
      if (e instanceof GatewayError && e.status === 404) {
        // an unknown world is a 404 too: tell them apart by the world's own state route
        return undefined;
      }
      throw e;
    }
  }

  houseCasterAct(world: string, body: { action: string; arg?: string; line?: string }, signal?: AbortSignal): Promise<unknown> {
    return this.json("POST", `/internal/v1/worlds/${encodeURIComponent(world)}/caster/act`, body, signal, 20_000);
  }

  // ---- public caster role (§1): a Bearer apiKey from /v1/start, not the service token
  async casterStart(world: string, callsign: string): Promise<{ apiKey: string; rid: string; world: { id: string }; state: unknown }> {
    const res = await this.fetchImpl(`${this.baseUrl}/v1/start`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ world, callsign, role: "caster" }), signal: AbortSignal.timeout(15_000) });
    if (!res.ok) throw new GatewayError(`caster start -> ${res.status}`, res.status);
    return (await res.json()) as { apiKey: string; rid: string; world: { id: string }; state: unknown };
  }

  async casterAct(apiKey: string, body: { action: string; arg?: string }, signal?: AbortSignal): Promise<unknown> {
    const t = AbortSignal.timeout(20_000);
    const res = await this.fetchImpl(`${this.baseUrl}/v1/act`, { method: "POST", headers: { "content-type": "application/json", authorization: `Bearer ${apiKey}` }, body: JSON.stringify(body), signal: signal ? AbortSignal.any([signal, t]) : t });
    if (!res.ok) throw new GatewayError(`caster act -> ${res.status}`, res.status);
    return res.json();
  }

  async casterState(apiKey: string): Promise<unknown> {
    const res = await this.fetchImpl(`${this.baseUrl}/v1/state`, { headers: { authorization: `Bearer ${apiKey}` }, signal: AbortSignal.timeout(15_000) });
    if (!res.ok) throw new GatewayError(`caster state -> ${res.status}`, res.status);
    return res.json();
  }
}

/** Minimal text/event-stream parser (WHATWG rules for `event:`, `data:`, comments, blank-line dispatch). */
export async function* parseSse(body: ReadableStream<Uint8Array>, signal?: AbortSignal): AsyncGenerator<SseEvent> {
  const dec = new TextDecoder();
  let buf = "";
  let event = "";
  let id: string | undefined;
  let data: string[] = [];
  const reader = body.getReader();
  try {
    while (!signal?.aborted) {
      const { value, done } = await reader.read();
      if (done) break;
      buf += dec.decode(value, { stream: true });
      let i: number;
      while ((i = buf.search(/\r?\n/)) >= 0) {
        const line = buf.slice(0, i);
        buf = buf.slice(buf[i] === "\r" ? i + 2 : i + 1);
        if (line === "") {
          if (data.length) yield { event: event || "message", data: data.join("\n"), ...(id !== undefined ? { id } : {}) };
          event = "";
          data = [];
        } else if (line.startsWith(":")) {
          yield { event: "ping", data: "" };
        } else {
          const c = line.indexOf(":");
          const field = c < 0 ? line : line.slice(0, c);
          const val = c < 0 ? "" : line.slice(c + 1).replace(/^ /, "");
          if (field === "event") event = val;
          else if (field === "data") data.push(val);
          else if (field === "id") id = val; // the last id persists (WHATWG)
        }
      }
    }
  } finally {
    reader.releaseLock();
  }
}
