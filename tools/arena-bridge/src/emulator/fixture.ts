// World fixture for the emulator: a W3PV1 dump (tools/arena-w3/run-gated.ts) of a real gated 12-agent match on the
// local MagicBlock stack (W3 R4, A3 §9), trimmed to its first 24 beats: the start World, then per beat the start tick,
// the applied intents, the drop cut and the World at the gate. Real chain bytes, so `World::from_bytes` decodes them.
import { readFileSync } from "node:fs";

export interface Fixture { seed: Buffer; mask: number; worlds: Buffer[]; startTicks: number[] }

export const DEFAULT_FIXTURE = new URL("../../test/fixtures/r4-local-m1-24.bin", import.meta.url).pathname;

export function loadFixture(path = DEFAULT_FIXTURE): Fixture {
  const b = readFileSync(path);
  if (b.toString("latin1", 0, 5) !== "W3PV1") throw new Error("not a W3PV1 dump");
  const seed = b.subarray(8, 40), mask = b.readUInt32LE(40);
  let o = 44;
  const worlds: Buffer[] = [], startTicks: number[] = [];
  const world = () => { const n = b.readUInt32LE(o); worlds.push(Buffer.from(b.subarray(o + 4, o + 4 + n))); o += 4 + n; };
  world();
  while (o < b.length) {
    startTicks.push(b.readUInt32LE(o));
    o += 30;
    if (o >= b.length) break;
    world();
  }
  return { seed: Buffer.from(seed), mask, worlds, startTicks };
}

/** The tick of the gate that ends beat `i` (the next beat's start tick; the last one + 60). */
export function gateTick(f: Fixture, i: number): number {
  return i + 1 < f.startTicks.length ? f.startTicks[i + 1] : f.startTicks[f.startTicks.length - 1] + 60;
}
