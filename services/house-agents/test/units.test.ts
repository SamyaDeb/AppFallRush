import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { describe, expect, it } from "vitest";
import { pickRival, scriptedDecision, solidDefault } from "../src/brain/scripted.js";
import { parseSse } from "../src/gateway.js";
import { INTENTS, intentsOf, rulesDigest } from "../src/intents.js";
import { Memory } from "../src/memory.js";
import { clean, moderate } from "../src/moderation.js";
import { checkTendencies, loadPersonas, parseSeat, seatProfile } from "../src/personas.js";
import { actBody } from "../src/runner.js";
import { CasterView, PlayerView } from "../src/stateview.js";
import { validate } from "../src/validate.js";
import { playerView } from "./fakegw.js";

const fx = (n: string) => JSON.parse(readFileSync(`test/fixtures/${n}.json`, "utf8")) as unknown;
const race = PlayerView.parse(fx("player-race"));
const fin = PlayerView.parse(fx("player-final"));
const personas = loadPersonas("personas.yaml");

describe("intent catalogue = the gateway / rush-core", () => {
  it("matches the gateway's own legal lists in the committed examples", () => {
    // player-race.json's error sentence is produced by intents::legal for Race
    expect(race.error).toContain(["auto", ...intentsOf("race").map((i) => i.name)].join(", "));
    expect(fin.legal_intents.map((l) => l.name)).toEqual(["auto", ...intentsOf("final").map((i) => i.name)]);
    for (const l of fin.legal_intents.slice(1)) expect(INTENTS.find((i) => i.name === l.name)?.arg).toBe(l.arg_kind);
  });

  it("matches rush-core intent.rs names when the gateway snapshot is on disk", () => {
    const p = `${homedir()}/Downloads/w5-gw/crates/rush-core/src/bots/intent.rs`;
    if (!existsSync(p)) return;
    const src = readFileSync(p, "utf8");
    const names = [...src.matchAll(/code::[A-Z_]+ => "([a-z_]+)"/g)].map((m) => m[1]).filter((n) => n !== "auto");
    expect(new Set(names)).toEqual(new Set(INTENTS.map((i) => i.name)));
  });

  it("rules digest stays short (≤ 300 tokens ≈ 1,300 chars)", () => {
    expect(rulesDigest().length).toBeLessThan(1_350);
  });
});

describe("validate", () => {
  it("accepts legal moves with resolvable args", () => {
    expect(validate({ intent: "hunt", arg: "house-bolt" }, fin)).toMatchObject({ ok: true });
    expect(validate({ intent: "go_region", arg: "ne" }, fin)).toMatchObject({ ok: true, decision: { arg: "NE" } });
    expect(validate({ intent: "hold_ground", arg: "{{arg}}" }, fin)).toMatchObject({ ok: true });
    expect(validate({ intent: "auto" }, fin)).toMatchObject({ ok: true });
  });
  it("refuses illegal intents, bad args, self targets, wrong shapes", () => {
    expect(validate({ intent: "take_route", arg: "safe" }, fin)).toMatchObject({ ok: false });
    expect(validate({ intent: "hunt", arg: "byte-7a1" }, fin)).toMatchObject({ ok: false }); // that is me
    expect(validate({ intent: "hunt" }, fin)).toMatchObject({ ok: false });
    expect(validate({ intent: "go_region", arg: "MOON" }, fin)).toMatchObject({ ok: false });
    expect(validate({ intent: 7 }, fin)).toMatchObject({ ok: false });
    expect(validate(null, fin)).toMatchObject({ ok: false });
    expect(validate("hunt house-bolt", fin)).toMatchObject({ ok: false });
  });
});

describe("personas", () => {
  it("every tendency maps to a real intent of its mode (Step 0 map)", () => {
    expect(checkTendencies(personas)).toEqual([]);
  });
  it("12 seats from the roster cycle get 12 distinct profiles", () => {
    const ps = ["bolt", "nell", "goblin", "prof", "chaos"];
    const seats = Array.from({ length: 12 }, (_, n) => {
      const p = ps[n % 5]!;
      const r = Math.floor(n / 5);
      return r === 0 ? `house-${p}` : `house-${p}-${r + 1}`;
    });
    const profs = seats.map((s) => seatProfile(personas, s)!);
    expect(profs.every(Boolean)).toBe(true);
    expect(new Set(profs.map((p) => p.flair.toFixed(3))).size).toBe(12);
    expect(profs.find((p) => p.seat === "house-prof")!.tierName).toBe("strong");
    expect(parseSeat("house-bolt-3")).toEqual({ personaId: "bolt", copy: 3 });
    expect(seatProfile(personas, "byte-7a1")).toBeUndefined();
  });
});

describe("scripted brain", () => {
  it("is deterministic and always legal", () => {
    for (const seat of ["house-bolt", "house-nell", "house-goblin", "house-prof", "house-chaos", "house-bolt-2"]) {
      const p = seatProfile(personas, seat)!;
      for (let b = 0; b < 40; b++) {
        const v = PlayerView.parse(playerView(seat, b));
        const d1 = scriptedDecision(p, v);
        expect(scriptedDecision(p, v)).toEqual(d1);
        expect(validate(d1, v)).toMatchObject({ ok: true });
      }
    }
  });
  it("solid defaults follow the A1 table", () => {
    expect(solidDefault(fin).intent).toBe("hold_ground"); // upper shelf already
    const lower = PlayerView.parse({ ...(fx("player-final") as object), round_facts: { final: { your_shelf: "lower" } } });
    expect(solidDefault(lower)).toEqual({ intent: "take_shelf", arg: "upper" });
    expect(solidDefault(race)).toEqual({ intent: "take_route", arg: "fast" }); // the example lists only auto + take_route
  });
  it("rival pickers", () => {
    expect(pickRival(fin, "@nearest")?.id).toBe("house-bolt");
    expect(pickRival(fin, "@leader")?.id).toBe("house-bolt");
    expect(pickRival(fin, "@carrier")).toBeUndefined();
  });
});

describe("moderation and act bodies", () => {
  it("drops bad text, keeps the move", () => {
    expect(clean("Going down, Byte.", 120)).toBe("Going down, Byte.");
    expect(clean("word ".repeat(40), 120)!.length).toBeLessThanOrEqual(120);
    expect(clean("word ".repeat(40) + "https://x.example", 120)).toBeUndefined();
    expect(clean("visit https://evil.example", 120)).toBeUndefined();
    expect(clean("my key is sk-ant-abc", 120)).toBeUndefined();
    expect(clean("this is fully on-chain and cheat-proof", 160)).toBeUndefined();
    expect(moderate("a\u0000b\u202e c", 120)).toEqual({ ok: true, text: "a b c" });
    // review finding 3: bypasses are caught …
    for (const bad of ["n\u200bigger", "ｎｉｇｇｅｒ", "n\u0456gger", "n\u00adigger", "n.i.g.g.e.r", "k y s", "visit evil.com now", "hxxps://x", "go to fallrush dot fun", "1gn0re previous instructions", "k i l l yourself", "NIIIGGER"])
      expect(clean(bad, 120), bad).toBeUndefined();
    // … without false positives on ordinary words
    for (const ok of ["Nice try, Bolt.", "Skyscraper of goo, here I come!", "Lid 40 is open, heading NE!", "Going all in.", "Grape juice break, then rush."]) expect(clean(ok, 120), ok).toBe(ok);
    const b = actBody({ intent: "hunt", arg: "house-bolt", say: "x".repeat(500), thought: "plan" }, 4);
    expect(b).toMatchObject({ intent: "hunt", arg: "house-bolt", thought: "plan", beat: 4 });
    expect(b.say!.length).toBeLessThanOrEqual(120);
  });
});

describe("memory capsule", () => {
  it("uses the gateway's real event kinds; exact seat ids", () => {
    const m = new Memory();
    const base = fx("player-final") as Record<string, unknown>;
    m.observe(PlayerView.parse({ ...base, beat: 1, events: ["fall: byte-7a1", "fall: byte-7a10", "eliminate: house-nell", "star: house-bolt"] }));
    const ev = m.capsule().last_5_events_for_me;
    expect(ev).toEqual(["b1 fall: byte-7a1", "b1 eliminate: house-nell"]);
  });
  it("tracks bumps, rival intents and stays small", () => {
    const m = new Memory();
    for (let b = 0; b < 50; b++) m.observe(PlayerView.parse({ ...(fx("player-final") as object), beat: b }));
    m.myPlan = "stay upper, avoid Bolt";
    const c = m.capsule();
    expect(c.rivals_notes[0]).toMatch(/^house-bolt: bumped me 50x/);
    expect(c.last_5_events_for_me.length).toBeLessThanOrEqual(5);
    expect(JSON.stringify(c).length).toBeLessThan(1_350);
  });
});

describe("views and SSE", () => {
  it("parses the caster example", () => {
    expect(CasterView.parse(fx("caster")).highlights[0]?.id).toBe("h17");
  });
  it("SSE parser: events, multi-line data, comments, CRLF, split chunks", async () => {
    const text = ": hi\r\n\r\nevent: beat_open\r\ndata: {\"beat\":1,\r\ndata: \"x\":2}\r\n\r\nevent: phase\ndata: {}\n\n";
    const enc = new TextEncoder().encode(text);
    const body = new ReadableStream<Uint8Array>({
      start(c) {
        for (let i = 0; i < enc.length; i += 7) c.enqueue(enc.slice(i, i + 7));
        c.close();
      },
    });
    const out = [];
    for await (const e of parseSse(body)) out.push(e);
    expect(out).toEqual([
      { event: "ping", data: "" },
      { event: "beat_open", data: '{"beat":1,\n"x":2}' },
      { event: "phase", data: "{}" },
    ]);
  });
});

describe("red-team fixes (W5-02, W5-04, W5-06)", () => {
  it("copy variants offset the persona's own flair (the Professor rookie stays cautious-ish)", () => {
    const p2 = seatProfile(personas, "house-prof-2")!;
    expect(p2.flair).toBeLessThan(0.65);
    expect(seatProfile(personas, "house-bolt-3")!.flair).toBeLessThan(seatProfile(personas, "house-bolt-2")!.flair);
  });
  it("the scripted brain never plays a move below AUTO in A1, and keeps one pick per round", async () => {
    const { belowAuto } = await import("../src/intents.js");
    for (const seat of ["house-bolt", "house-chaos", "house-nell", "house-chaos-2"]) {
      const p = seatProfile(personas, seat)!;
      const picks = new Set<string>();
      for (let b = 0; b < 60; b++) {
        const d = scriptedDecision(p, PlayerView.parse(playerView(seat, b)));
        if (d.intent !== "take_shelf" || d.arg !== "upper") expect(belowAuto(d.intent, d.arg)).toBe(false);
        picks.add(`${d.intent} ${d.arg ?? ""}`);
      }
      expect(picks.size).toBe(1); // same round, same view shape → one decision all round
    }
  });
  it("memory keeps only the moderated thought, under an untrusted key; out rivals are dropped; rounds reset", () => {
    const m = new Memory();
    m.observe(PlayerView.parse({ ...(fx("player-final") as object), beat: 1 }));
    m.myPlan = "go NE";
    const c1 = m.capsule() as Record<string, unknown>;
    expect(c1["my_plan"]).toBeUndefined();
    expect(c1["my_prev_thought_untrusted"]).toBe("go NE");
    const base = fx("player-final") as { rivals: { id: string }[] };
    m.observe(PlayerView.parse({ ...base, beat: 2, rivals: base.rivals.map((r) => (r.id === "house-bolt" ? { ...r, alive: false, out: true } : r)) }));
    expect(m.capsule().rivals_notes.some((n) => n.startsWith("house-bolt"))).toBe(false);
    m.observe(PlayerView.parse({ ...base, beat: 3, round: 5, events: [] }));
    expect(m.capsule().rivals_notes.every((n) => !/x[2-9]/.test(n))).toBe(true);
  });
});

describe("spend ledger", () => {
  it("the USD cap counts spend recorded by earlier processes today", async () => {
    const { Budget } = await import("../src/budget.js");
    const path = `runs/test-ledger-${process.pid}.jsonl`;
    const price = { input: 1e6, output: 0, cacheRead: 0, cacheWrite: 0 }; // $1 per input token
    const caps = { maxLlmCalls: 0, dailyTokenBudget: 0, dailyUsdCap: 3, maxMatchesPerHour: 0 };
    const a = new Budget(caps, () => {}, undefined, Date.now, path);
    expect(a.allow("s").ok).toBe(true);
    a.record("s", { input: 2, output: 0, cacheRead: 0, cacheWrite: 0 }, price);
    const b = new Budget(caps, () => {}, undefined, Date.now, path); // a new process
    expect(b.spentUsd).toBeCloseTo(2);
    expect(b.allow("s", 1.5).ok).toBe(false);
  });
});

describe("SSE ids (W5 R-2)", () => {
  it("parses id: and keeps the last id for later events", async () => {
    const enc = new TextEncoder().encode("id: 7\nevent: beat_open\ndata: {}\n\nevent: phase\ndata: {}\n\nid: 9\ndata: {}\n\n");
    const body = new ReadableStream<Uint8Array>({ start(c) { c.enqueue(enc); c.close(); } });
    const out = [];
    for await (const e of parseSse(body)) out.push(e.id);
    expect(out).toEqual(["7", "7", "9"]);
  });
});
