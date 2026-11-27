// Prompt size report (count_tokens: no generation). tsx src/tokens.ts <env file>
import Anthropic from "@anthropic-ai/sdk";
import { rulesDigest } from "./intents.js";
import { systemPrompt } from "./prompt.js";
import { loadPersonas, seatProfile } from "./personas.js";
process.loadEnvFile(process.argv[2]!);
const c = new Anthropic({ apiKey: process.env.LLM_API_KEY_ANTHROPIC });
const f = loadPersonas("personas.yaml");
const n = async (t: string) => (await c.messages.countTokens({ model: "claude-haiku-5-5", messages: [{ role: "user", content: t }] })).input_tokens;
const base = await n("x");
const p = seatProfile(f, "house-bolt")!;
console.log("base", base, "digest", (await n("x" + rulesDigest())) - base, "voice", (await n("x" + p.persona.voice)) - base, "system", (await n("x" + systemPrompt(p))) - base);

// per-mode user messages from a live gateway world (mock chain), when GW is given: tsx src/tokens.ts <env> <gw url> <world>
if (process.argv[3] && process.argv[4]) {
  const { Gateway } = await import("./gateway.js");
  const { PlayerView } = await import("./stateview.js");
  const { userMessage } = await import("./prompt.js");
  const { Memory } = await import("./memory.js");
  const gw = new Gateway(process.argv[3], process.env["ARENA_SERVICE_TOKEN"]!);
  const v = PlayerView.parse(await gw.seatState(process.argv[4], "house-prof"));
  const um = userMessage(v, new Memory());
  console.log("mode", v.mode, "beat", v.beat, "rivals", v.rivals.length, "user_chars", um.length, "user_tokens", (await n(um)) - base);
}
