import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { ScriptedBrain } from "../src/brain/scripted.js";
import type { Brain, BrainResult, DecideCtx } from "../src/brain/types.js";
import { Gateway } from "../src/gateway.js";
import { Metrics } from "../src/metrics.js";
import { loadPersonas, seatProfile } from "../src/personas.js";
import { WorldRunner } from "../src/runner.js";
import { FakeGateway } from "./fakegw.js";

const personas = loadPersonas("personas.yaml");
const until = async (f: () => boolean, ms = 3_000): Promise<void> => {
  const t = Date.now();
  while (!f()) {
    if (Date.now() - t > ms) throw new Error("timed out waiting");
    await new Promise((r) => setTimeout(r, 10));
  }
};

class SlowBrain implements Brain {
  readonly kind = "slow";
  calls = 0;
  aborted = 0;
  async decide(ctx: DecideCtx): Promise<BrainResult> {
    this.calls++;
    await new Promise<void>((r) => ctx.signal.addEventListener("abort", () => (this.aborted++, r())));
    return { decision: { intent: "hunt", arg: "house-nell" }, source: "llm" };
  }
}

class ThrowBrain implements Brain {
  readonly kind = "throw";
  async decide(): Promise<BrainResult> {
    throw new Error("boom");
  }
}

describe("WorldRunner against a fake gateway", () => {
  let fg: FakeGateway;
  let gw: Gateway;
  beforeEach(async () => {
    fg = new FakeGateway();
    await fg.start();
    gw = new Gateway(fg.url, fg.token);
  });
  afterEach(async () => {
    await fg.close();
  });

  const runner = (brain: Brain, opts: Partial<{ decisionTimeoutMs: number; staleMs: number }> = {}) =>
    new WorldRunner(gw, "w-1", (s) => seatProfile(personas, s), () => brain, new Metrics(), { decisionTimeoutMs: opts.decisionTimeoutMs ?? 6_000, deadlineMarginMs: 300, staleMs: opts.staleMs ?? 30_000, log: () => {} });

  it("acts once per house seat per beat (never for byte seats) and stops at phase ended", async () => {
    const r = runner(new ScriptedBrain());
    const done = r.run();
    await until(() => fg.subscribers === 1);
    fg.open(0);
    await until(() => fg.acts.length === 3);
    fg.resolve(0);
    fg.open(1);
    await until(() => fg.acts.length === 6);
    fg.end();
    await done;
    expect(r.done).toBe(true);
    expect(new Set(fg.acts.map((a) => a.seat))).toEqual(new Set(fg.seats));
    expect(fg.acts.every((a) => typeof a.body["beat"] === "number")).toBe(true);
    // scripted final default on the lower shelf = take_shelf upper (or a persona tendency); always legal
    for (const a of fg.acts) expect(["take_shelf", "hold_ground", "hunt", "bait", "go_region"]).toContain(a.body["intent"]);
  });

  it("times out a slow brain into intent auto, inside the deadline", async () => {
    const slow = new SlowBrain();
    const r = runner(slow, { decisionTimeoutMs: 400 });
    const done = r.run();
    await until(() => fg.subscribers === 1);
    const t0 = Date.now();
    fg.open(0, 8);
    await until(() => fg.acts.length === 3);
    expect(Date.now() - t0).toBeLessThan(1_500);
    expect(fg.acts.every((a) => a.body["intent"] === "auto")).toBe(true);
    expect(slow.aborted).toBe(3);
    fg.end();
    await done;
  });

  it("uses the beat deadline when it is shorter than the timeout", async () => {
    const r = runner(new SlowBrain(), { decisionTimeoutMs: 6_000 });
    const done = r.run();
    await until(() => fg.subscribers === 1);
    const t0 = Date.now();
    fg.open(0, 1); // 1 s deadline − 0.3 s margin
    await until(() => fg.acts.length === 3);
    expect(Date.now() - t0).toBeLessThan(1_200);
    expect(fg.acts.every((a) => a.body["intent"] === "auto")).toBe(true);
    fg.end();
    await done;
  });

  it("a throwing brain plays auto, the runner survives", async () => {
    const r = runner(new ThrowBrain());
    const done = r.run();
    await until(() => fg.subscribers === 1);
    fg.open(0);
    await until(() => fg.acts.length === 3);
    expect(fg.acts.every((a) => a.body["intent"] === "auto")).toBe(true);
    fg.end();
    await done;
  });

  it("reconnects after an SSE drop and catches up on the open beat", async () => {
    const r = runner(new ScriptedBrain());
    const done = r.run();
    await until(() => fg.subscribers === 1);
    fg.open(0);
    await until(() => fg.acts.length === 3);
    fg.resolve(0);
    fg.dropSse();
    fg.beat = 1; // beat 1 opens while we are disconnected: no beat_open reaches us
    await until(() => fg.acts.filter((a) => a.beat === 1).length === 3, 5_000);
    await until(() => fg.subscribers === 1);
    fg.end();
    await done;
  });

  it("never sends two decisions for one seat and beat", async () => {
    const r = runner(new ScriptedBrain());
    const done = r.run();
    await until(() => fg.subscribers === 1);
    fg.open(0);
    fg.open(0); // duplicate event
    await until(() => fg.acts.length >= 3);
    await new Promise((res) => setTimeout(res, 100));
    expect(fg.acts.length).toBe(3);
    fg.end();
    await done;
  });

  it("a wrong service token ends run() (401 is fatal, no retry loop)", async () => {
    const bad = new Gateway(fg.url, "wrong-token-wrong-token");
    const r = new WorldRunner(bad, "w-1", (s) => seatProfile(personas, s), () => new ScriptedBrain(), new Metrics(), { decisionTimeoutMs: 1_000, deadlineMarginMs: 300, staleMs: 30_000, log: () => {} });
    await r.run();
    expect(r.done).toBe(true);
    expect(fg.acts).toHaveLength(0);
  });

  it("a lost phase:ended event still ends run() (state shows phase ended while status is running)", async () => {
    const r = new WorldRunner(gw, "w-1", (s) => seatProfile(personas, s), () => new ScriptedBrain(), new Metrics(), { decisionTimeoutMs: 1_000, deadlineMarginMs: 300, staleMs: 30_000, pollMs: 100, log: () => {} });
    const done = r.run();
    await until(() => fg.subscribers === 1);
    fg.open(0);
    await until(() => fg.acts.length === 3);
    fg.sendPhase = false;
    fg.end();
    await done;
    expect(r.done).toBe(true);
  });

  it("seats known from createWorld act on a beat that opened before we subscribed", async () => {
    fg.beat = 0; // beat 0 is open, no beat_open will be sent to us
    const r = runner(new ScriptedBrain());
    r.addSeats(fg.seats);
    const done = r.run();
    await until(() => fg.acts.length === 3);
    expect(fg.acts.every((a) => a.beat === 0)).toBe(true);
    fg.end();
    await done;
  });
});

describe("live seats only (the R-8 finding)", () => {
  it("a catch-up probe does not act for a seat the open beat did not name", async () => {
    const fg = new FakeGateway();
    await fg.start();
    try {
      const gw = new Gateway(fg.url, fg.token);
      const r = new WorldRunner(gw, "w-1", (s) => seatProfile(personas, s), () => new ScriptedBrain(), new Metrics(), { decisionTimeoutMs: 1_000, deadlineMarginMs: 300, staleMs: 30_000, pollMs: 100, log: () => {} });
      r.addSeats(fg.seats);
      const done = r.run();
      await until(() => fg.subscribers === 1);
      fg.open(1, 8, ["house-bolt"]); // nell and prof are alive but not live (e.g. qualified)
      await new Promise((res) => setTimeout(res, 600)); // several catch-up probes
      expect(fg.acts.filter((a) => a.beat === 1).map((a) => a.seat)).toEqual(["house-bolt"]);
      fg.end();
      await done;
    } finally {
      await fg.close();
    }
  });
});
