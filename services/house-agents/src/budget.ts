// Budget caps, in code (never in prompts): a hard ceiling on LLM calls for the process, tokens per agent seat per UTC
// day, a global USD cap per UTC day, and matches per hour. At 80 % an alert is logged once; at 100 % the seat (or
// everyone, for the USD / call caps) switches to the scripted brain, labelled "resting".
import { appendFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
import { dirname } from "node:path";
import type { Metrics } from "./metrics.js";

export interface Price {
  /** USD per million tokens */
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
}

export interface BudgetCaps {
  maxLlmCalls: number; // 0 = none
  dailyTokenBudget: number; // per seat; 0 = none
  dailyUsdCap: number; // 0 = none
  maxMatchesPerHour: number; // 0 = none
}

function day(now: number): string {
  return new Date(now).toISOString().slice(0, 10);
}

export class Budget {
  private calls = 0;
  private usd = 0;
  private usdDay = "";
  private tokens = new Map<string, number>();
  private tokensDay = "";
  private matches: number[] = [];
  private alerted = new Set<string>();
  /** USD reserved by calls in flight (settled by record() or release()). */
  private pending = 0;

  constructor(
    readonly caps: BudgetCaps,
    private readonly log: (o: Record<string, unknown>) => void = () => {},
    private readonly metrics?: Metrics,
    private readonly now: () => number = Date.now,
    /** A spend ledger shared by every process (jsonl: {day, usd}); the USD cap counts all of them. */
    private readonly ledger?: string,
  ) {
    if (ledger && existsSync(ledger)) {
      const d = day(this.now());
      this.usdDay = d;
      for (const l of readFileSync(ledger, "utf8").split("\n")) {
        try {
          const x = JSON.parse(l) as { day?: string; usd?: number };
          if (x.day === d && typeof x.usd === "number") this.usd += x.usd;
        } catch {
          /* skip a torn line */
        }
      }
    }
  }

  private spend(usd: number): void {
    this.usd += usd;
    if (this.ledger && usd > 0) {
      mkdirSync(dirname(this.ledger), { recursive: true });
      appendFileSync(this.ledger, JSON.stringify({ day: this.usdDay, usd: Number(usd.toFixed(8)) }) + "\n");
    }
  }

  private roll(): void {
    const d = day(this.now());
    if (d !== this.usdDay) {
      this.usdDay = d;
      this.usd = 0;
      this.alerted.clear(); // alerts fire once per day
    }
    if (d !== this.tokensDay) {
      this.tokensDay = d;
      this.tokens.clear();
    }
  }

  /** May this seat make an LLM call now? Reserves the call and `estUsd` (calls in flight count against the cap). */
  allow(seat: string, estUsd = 0): { ok: true } | { ok: false; why: string } {
    this.roll();
    if (this.caps.maxLlmCalls && this.calls >= this.caps.maxLlmCalls) return { ok: false, why: "call ceiling" };
    if (this.caps.dailyUsdCap && this.usd + this.pending + estUsd > this.caps.dailyUsdCap) return { ok: false, why: "daily USD cap" };
    if (this.caps.dailyTokenBudget && (this.tokens.get(seat) ?? 0) >= this.caps.dailyTokenBudget) return { ok: false, why: "seat token budget" };
    this.calls++;
    this.pending += estUsd;
    return { ok: true };
  }

  /** A reserved call that produced no usage. `billed`: an abort / 5xx / network error may have been billed, so it is
   *  charged at the estimate; a 4xx is not billed and is only un-reserved. */
  release(seat: string, estUsd: number, billed = true): void {
    this.pending = Math.max(0, this.pending - estUsd);
    if (billed) this.spend(estUsd);
    void seat;
  }

  record(seat: string, u: { input: number; output: number; cacheRead: number; cacheWrite: number }, price: Price, estUsd = 0): number {
    this.roll();
    this.pending = Math.max(0, this.pending - estUsd);
    const cost = (u.input * price.input + u.output * price.output + u.cacheRead * price.cacheRead + u.cacheWrite * price.cacheWrite) / 1e6;
    this.spend(cost);
    const t = (this.tokens.get(seat) ?? 0) + u.input + u.output + u.cacheRead + u.cacheWrite;
    this.tokens.set(seat, t);
    this.metrics?.gauge("house_usd_today", Number(this.usd.toFixed(6)));
    if (this.caps.dailyUsdCap) this.alert("usd", this.usd / this.caps.dailyUsdCap);
    if (this.caps.dailyTokenBudget) this.alert(`tokens:${seat}`, t / this.caps.dailyTokenBudget);
    if (this.caps.maxLlmCalls) this.alert("calls", this.calls / this.caps.maxLlmCalls);
    return cost;
  }

  private alert(key: string, frac: number): void {
    for (const lvl of [0.8, 1]) {
      const k = `${key}@${lvl}`;
      if (frac >= lvl && !this.alerted.has(k)) {
        this.alerted.add(k);
        this.metrics?.inc("house_budget_alerts_total", { cap: key.split(":")[0]!, level: String(lvl) });
        this.log({ ev: lvl === 1 ? "budget_exhausted_resting" : "budget_alert_80", cap: key, frac: Number(frac.toFixed(3)) });
      }
    }
  }

  /** Call when a match starts. False = over HOUSE_MAX_MATCHES_PER_HOUR (the match runs scripted). */
  startMatch(): boolean {
    const t = this.now();
    this.matches = this.matches.filter((x) => t - x < 3_600_000);
    if (this.caps.maxMatchesPerHour && this.matches.length >= this.caps.maxMatchesPerHour) return false;
    this.matches.push(t);
    return true;
  }

  get spentUsd(): number {
    this.roll();
    return this.usd;
  }
  get callCount(): number {
    return this.calls;
  }
}
