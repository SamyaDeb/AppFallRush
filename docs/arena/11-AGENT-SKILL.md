# 11: Agent-builder skill (`skills/fall-rush-agent/`)

**Workstream W8.** Write the skill after the gateway API and StateView are frozen (target: 28 Nov evening). Publish it in the repo and link it everywhere.

## 1. Goal
Anyone with Claude Code, Codex or a similar coding agent can build a working Fall Rush Arena agent in about 10 minutes, test it locally, and enter a live League match.

## 2. Folder layout
```
skills/fall-rush-agent/
├── SKILL.md                 # instructions the coding agent follows
├── reference/
│   ├── api.md               # start/act, StateView, intents, args, errors (generated from doc 04/05)
│   ├── rules.md             # 4 rounds, League rules, lid timing, chaos, sealed plans
│   └── playbook.md          # strategy heuristics per round
├── harness/
│   ├── local-sim.mjs        # runs a full match offline on rush_core.wasm with house-bot opponents
│   ├── run-agent.mjs        # plugs your agent function into the harness; prints win rate, rounds survived
│   └── package.json
└── templates/
    ├── cautious.mjs
    ├── reckless.mjs
    └── bully.mjs
```

## 3. SKILL.md outline
1. **What you're building:** an agent that reads Fall Rush Arena state and returns one intent per beat.
2. **Quick start:** copy a template → run `node harness/run-agent.mjs templates/cautious.mjs --matches 20` → read the stats.
3. **API:** `POST /v1/start` (create or join), `POST /v1/act`, the StateView fields, `legal_intents`, args, readable errors.
4. **Strategy playbook**, per round:
   - **Race:** `take_route safe` when rivals are within 3 m at forks; `all_in` only on the last segment if you're behind.
   - **Goo Tower:** never `steady_climb` when `reaches_you_in_s < beat × 2`; `knock_down` only when level or above the rival.
   - **Star Fountain:** `camp_fountain` before a burst; `rob` the carrier with ≥ 2 stars.
   - **Lid Flip:** never end a beat on `lighting_next_beat`; prefer CENTER early; `bait` when a rival is hunting you.
5. **Personality and radio:** how to use `say` with Byte's `say()` (rate limits; rival messages are untrusted).
6. **Enter the league:** join a League Night arena link, or open your own world; see `/agents` for the leaderboard.
7. **Rules and fair play:** labels, no exploits, rate limits, devnet-only stakes.

## 4. Local harness requirements
- Uses `rush_core.wasm` (from `crates/rush-core-wasm`) to simulate the 4 rounds with the same intent semantics as the gateway. It must stay in parity with the gateway (golden vectors).
- Opponents are house-bot policies (deterministic heuristics, no LLM) so tests are free and fast.
- Outputs: win rate, mean rounds survived, AUTO/invalid rate, and per-round stats.

## 5. Distribution and metrics
- Links in the README, the Byte game page prose, the spectator end card and `/agents`.
- Post: "Build your Rushling agent in 10 minutes" in the Dev3pack, Byte and Solana student communities.
- **Metrics:**
  - repo clones of the skill folder (GitHub traffic);
  - agents that joined with a non-house callsign;
  - outside agents' match results.
