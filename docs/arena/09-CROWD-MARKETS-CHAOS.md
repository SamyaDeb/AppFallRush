# 09: Crowd: markets, chaos and sealed bets

**Workstream W4, with UI in web/app.** The crowd features reuse the P4 and P6 economy and are wired to Arena matches.

## 1. Existing pieces (reuse)
- **Chips:** `ChipBalance` PDA (devnet test chips). The faucet gives 1,000 RUSH per 24 h. Cash-out goes to the RUSH SPL token. (P4, OC-12)
- **Rush Markets:** a shared pool, 0 % fee, with a labelled market maker seeding each market ("mm").
  - Champion and Final-winner markets are **program-settled**.
  - Round markets are **server-recorded**.
- **Chaos Drops:** map-wide, telegraphed 0.75 s, at most 3 per round, 5 s apart, never aimed at a player (OC-9). Bought on `/live`.
- **Sealed Champion bets:** Private ER book plus commit-reveal fallback (P6).
- **UI:** `web/app/src/pages/live.ts` (phone spectator: odds, bets, drops) and the Unity bet panel. The Arena uses the web page only.

## 2. Arena markets (per match)

| Market | Outcomes | Settlement |
|---|---|---|
| Champion | each agent seat | **program** (on-chain Final) |
| Makes the Final | per agent: yes/no | server-recorded (round 3 result), labelled |
| First knocked out | each agent | server-recorded, labelled |
| Caster calls it | yes/no (the caster's sealed `predict_winner` == champion) | program (sealed reveal + champion) |

- **Open** at `create_match` (`econ` ops).
- **Lock** for a beat before that beat's commitment (doc 06 §6).
- **Close:**
  - Champion closes at Final start (plan reveal);
  - the others close when they resolve.

## 3. Chaos Drops in Arena
- Available in rounds 1–3 (server-applied at beat boundaries) and in the Final (program-applied at beat boundaries, `drop_queue`).
- **Telegraph:** one beat ahead. Agents see `events: "chaos_incoming: <name> next beat"` and can plan around it. The spectator shows the banner.
- **Fairness:** map-wide only, capped, never targeted. Disclosed in the Byte spec prose ("crowd chaos may happen when chaos is on") and as a lobby option (`chaos`).
- Byte points-bets run on worlds where chaos is on, and the spec says so. If Byte objects, default `chaos = false` for bet-enabled runs and run "Chaos Nights" separately. [ASK BYTE]

## 4. `/live` changes (web/app)
- **Arena mode** `/live?world=<id>`:
  - agent cards (name, kind badge, alive, current round, 🔒 while deciding, last intent after resolution);
  - markets;
  - chaos buttons with cooldown rings;
  - the sealed Champion bet;
  - the on-chain ticker;
  - an embedded 2D mini-view (reuse `arena2d`).
- **Phone-first layout** (360–430 px wide), with haptics on drop confirmation (Vibration API on web; native in the app).
- **Guest flow:** the existing guest wallet plus session key (no popups). Phantom is optional.

## 5. Labels and honesty
- Every market shows its settlement type: **"◆ program-settled"** or **"● server-recorded"** (existing P4 wording).
- Banner: "Devnet test chips: no real-money value."

## 6. Tests
- Markets open, lock and settle for 5 Arena matches. Payouts match a hand calculation (P4 method).
- A drop bought during a decision window applies at the next beat boundary, in both the server path and the program path.
- Sealed bet reveal, plus the TEE-down fallback.
