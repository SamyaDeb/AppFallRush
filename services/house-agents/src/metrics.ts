// Prometheus text metrics (like the gateway's /metrics): decisions by source, invalid replies, tokens in / out /
// cached, latency p50 / p95 per persona and per model. Labels are persona ids and model names, never secrets.

type Key = string;

function key(labels: Record<string, string>): Key {
  return Object.keys(labels)
    .sort()
    .map((k) => `${k}="${labels[k]!.replace(/["\\\n]/g, "_")}"`)
    .join(",");
}

export class Metrics {
  private counters = new Map<string, Map<Key, number>>();
  private samples = new Map<string, Map<Key, number[]>>();
  private gauges = new Map<string, number>();

  inc(name: string, labels: Record<string, string>, by = 1): void {
    let m = this.counters.get(name);
    if (!m) this.counters.set(name, (m = new Map()));
    const k = key(labels);
    m.set(k, (m.get(k) ?? 0) + by);
  }

  observe(name: string, labels: Record<string, string>, v: number): void {
    let m = this.samples.get(name);
    if (!m) this.samples.set(name, (m = new Map()));
    const k = key(labels);
    const a = m.get(k) ?? [];
    a.push(v);
    if (a.length > 5_000) a.splice(0, a.length - 5_000);
    m.set(k, a);
  }

  gauge(name: string, v: number): void {
    this.gauges.set(name, v);
  }

  counter(name: string, labels: Record<string, string>): number {
    return this.counters.get(name)?.get(key(labels)) ?? 0;
  }

  sum(name: string, filter: (k: Key) => boolean = () => true): number {
    let s = 0;
    for (const [k, v] of this.counters.get(name) ?? []) if (filter(k)) s += v;
    return s;
  }

  values(name: string): Map<Key, number[]> {
    return this.samples.get(name) ?? new Map();
  }

  render(): string {
    const out: string[] = [];
    for (const [name, m] of this.counters) {
      out.push(`# TYPE ${name} counter`);
      for (const [k, v] of m) out.push(`${name}{${k}} ${v}`);
    }
    for (const [name, m] of this.samples) {
      out.push(`# TYPE ${name} summary`);
      for (const [k, a] of m) {
        for (const q of [0.5, 0.95]) out.push(`${name}{${k}${k ? "," : ""}quantile="${q}"} ${quantile(a, q).toFixed(1)}`);
        out.push(`${name}_count{${k}} ${a.length}`);
      }
    }
    for (const [name, v] of this.gauges) out.push(`# TYPE ${name} gauge`, `${name} ${v}`);
    return out.join("\n") + "\n";
  }
}

export function quantile(a: number[], q: number): number {
  if (!a.length) return 0;
  const s = [...a].sort((x, y) => x - y);
  return s[Math.min(s.length - 1, Math.max(0, Math.ceil(q * s.length) - 1))]!;
}
