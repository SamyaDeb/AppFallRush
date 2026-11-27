// gitleaks-style scan (hard rule: secrets), the pattern of the gateway's tests/secrets.rs: no secret in this
// service's files, run outputs or logs. HOUSE_SCAN_DIRS (colon-separated) adds directories (a deployment's logs).
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { loadConfig, Secret } from "../src/config.js";
import { inspect } from "node:util";

const RULES: [string, RegExp][] = [
  ["anthropic key", /sk-ant-[A-Za-z0-9_-]{20,}/],
  ["openai key", /\bsk-(proj-)?[A-Za-z0-9]{32,}/],
  ["aws key id", /\bAKIA[0-9A-Z]{16}\b/],
  ["private key block", /-----BEGIN [A-Z ]*PRIVATE KEY-----/],
  ["solana keypair json", /\[\s*(\d{1,3}\s*,\s*){63}\d{1,3}\s*\]/],
  ["bearer token", /bearer\s+[A-Za-z0-9_\-.=]{24,}/i],
  ["secret assignment", /^\s*(export\s+)?[A-Z_]*(SECRET|TOKEN|SALT_KEY|API_KEY|PASSWORD|PRIVATE)[A-Z_]*[ \t]*=[ \t]*['"]?[^\s'"$#]{8,}/im],
];

function walk(d: string, out: string[]): void {
  let names: string[];
  try {
    names = readdirSync(d);
  } catch {
    return;
  }
  for (const n of names) {
    if (n === "node_modules" || n === ".git" || n === "dist") continue;
    const p = join(d, n);
    if (statSync(p).isDirectory()) walk(p, out);
    else out.push(p);
  }
}

describe("secrets", () => {
  it("no secret in the service's files, run outputs or logs", () => {
    const files: string[] = [];
    walk(".", files);
    for (const d of (process.env["HOUSE_SCAN_DIRS"] ?? "").split(":").filter(Boolean)) walk(d, files);
    const hits: string[] = [];
    for (const f of files) {
      if (f.endsWith("secrets.test.ts")) continue; // holds the patterns
      let t: string;
      try {
        t = readFileSync(f, "utf8");
      } catch {
        continue;
      }
      for (const [name, re] of RULES) if (re.test(t)) hits.push(`${f}: ${name}`);
    }
    expect(hits).toEqual([]);
  });

  it("Secret never prints its value; config errors name variables, not values", () => {
    const s = new Secret("sk-ant-api03-SHOULDNEVERAPPEAR-xxxxxxxxxxxxxxxx");
    expect(String(s)).toBe("<redacted>");
    expect(JSON.stringify({ s })).not.toContain("SHOULDNEVER");
    expect(inspect({ s })).not.toContain("SHOULDNEVER");
    try {
      loadConfig({ ARENA_SERVICE_TOKEN: "short", LLM_API_KEY_ANTHROPIC: "sk-ant-api03-SHOULDNEVERAPPEAR" });
      throw new Error("expected a throw");
    } catch (e) {
      expect(String((e as Error).message)).toContain("ARENA_SERVICE_TOKEN");
      expect(String((e as Error).message)).not.toContain("SHOULDNEVER");
    }
  });
});
