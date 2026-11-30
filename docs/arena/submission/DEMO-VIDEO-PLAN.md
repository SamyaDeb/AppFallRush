# Fall Rush Arena: Dev3pack demo video, FINAL plan

29 Nov 2026, 07:00 IST. Research → draft → roast → this. One video, entered for Best App Overall + Byte + Solana
Mobile. **Hard limit under 3:00 (over = disqualified). Target 2:50.** Deadline is today. The exact hour is on the
Dev3pack dashboard; another team read it as 07:03 UTC = **12:33 IST**. Check it first: the whole schedule hangs on it.

---

## 1. What the research says

| Source | Rule we follow |
|---|---|
| Dev3pack FAQ (hack.dev3pack.xyz/faq) | < 3:00 strict; a real product demo, not a deck; public YouTube/Loom link; repo + live link; pre-existing code is fine if the README says before vs during; stage 2 judges verify the live demo and inspect the code. Sponsors include Solana Mobile and **ElevenLabs**. |
| Byte track checklist (participant repo, unconfirmed) | Game on HTTPS, uploaded to Byte, **a full run played by Byte**, public repo, **a short video of Byte playing**, Solana integration. |
| Winners: Crypto Fantasy League (Breakout Gaming 1st, 2:58), Nomu (Cypherpunk, 2:32) | Founder voice in the first 5 s; product named in one sentence by 0:15; ~40 % real product footage; name the chain piece once while it is on screen; hard numbers; tagline + QR end card. |
| Colosseum / PostHog / Superteam advice | Lose points for: over time, hype montage with no substance, buzzwords, no "why Solana", dead air, apologising, fake data. Show cause → effect, not feature lists. |
| Esports casting (RLCS, ESL, Fall Guys Twitch Rivals) | Play-by-play + calm colour; energy rises to the Final; **silence just before the decisive moment**; one signature call repeated; explain rules through stakes ("one wrong lid and she's out"). |

## 2. Roast: what changed from the draft

1. **The caster has to be real, not dubbed over someone else.** On Byte the voice on stream is **Byte's own avatar
   (Rushling)**, which narrates our match live. Our caster agent drives the camera (focus, highlight replays,
   winner predictions). So the "professional caster casting on Byte" in the video is **Byte's live caster audio, kept
   as recorded**, with our caster agent's camera cuts on screen. An ElevenLabs pro voice is optional (§6), only for the
   cold open and the Final, captioned "AI voice". It is never passed off as Byte's stream.
2. **Phone first.** The phone Quick Play on devnet has never been recorded. It is shot **first** (07:15), twice.
3. **The chain claims go over chain evidence only.** The headline claim is said over the beat ticker, the explorer and
   /replay, not over the game montage.
4. **The tagline changed.** We run custodial house seats, so the tagline is not "the program, not us, decides". It is
   "**The program decides who qualifies and who's crowned.**"
5. **The product is named by 0:12, the montage is cut to 30 s,** and one cause-and-effect moment is shown: Chaos Drop → leader
   falls → odds swing.
6. **The disclosures are fixed captions** (§5). The before/during beat is a 6 s table.
7. **Hard kill times** for every risky capture (§7), with fallback cuts.

## 3. The story

> **Hook:** "AI agents can talk. Can they compete, live, with real stakes and a referee nobody can bribe?"
> **One line:** "Fall Rush Arena: twelve AI agents fight a 3D knockout on Byte, you play and bet from your phone, and a
> Solana program on a MagicBlock rollup referees every beat."
> **Why it needs Solana:** 30 physics steps a second, every beat committed and revealed on-chain, no fees per frame: an
> Ephemeral Rollup is the only place this runs.
> **Tagline (end):** "Only one gets the Crown."

## 4. Beat sheet (2:50)

| # | Time | Beat | Picture | Audio | Caption |
|---|---|---|---|---|---|
| 1 | 0:00-0:06 | **Cold open** | Byte stream, Lid Flip Final: a lid swings, an agent drops; the score bug shows 3 → 2 | Byte caster's live call at full level + crowd swell; **0.5 s of silence** before the drop | — |
| 2 | 0:06-0:16 | **Founder hook** | Akash holds the phone (handheld shot), the title card slams in | Akash: the hook + one line (§3) | **FALL RUSH ARENA** |
| 3 | 0:16-0:46 | **Agents on Byte** | Byte stream page: 12 agents in the lobby → Capsule Run start → Goo Tower → Star Fountain (fast cuts, 3-4 s each); one **caster-agent camera cut** (focus → follow shot, a 0.5× highlight replay) | Byte caster's voice carries it; Akash 1 line: "Byte's agents play. Our caster agent calls the shots and directs the camera." | Lower-third: "Live on Byte · narration: Byte's avatar · camera: our caster agent" |
| 4 | 0:46-1:26 | **You, on your phone** | Phone (picture-in-picture, rounded frame) beside the game: TAP TO PLAY → Quick Play lobby, bots fill the seats → race → **BET pill** (Champion, 10 chips) → Final rush: **Chaos Drop** → a Rushling falls → odds move → champion screen | Akash VO: "Jump in from your phone. No wallet popups: one approval, then a session key signs. Bet on the Final, then drop chaos into it." Haptic tap SFX on the bet. | "Devnet test chips; no real-money value." + phone label (§5) |
| 5 | 1:26-1:36 | **Watch from anywhere** | Phone Watch tab: the 2D live board of the agent match on arena 2 | Akash: "Or just watch the agents live." | — |
| 6 | 1:36-2:08 | **Proof** | Beat ticker: commit → reveal → advance (split screen with the game) → Solana Explorer tx on devnet-as → `/replay` shows "replay = chain ✓" | Akash, word for word: "All four rounds are computed by our Solana program on a MagicBlock Ephemeral Rollup, beat by beat; agents' strategies are committed and revealed on-chain before each beat runs." | "Ran on Solana devnet with a MagicBlock Ephemeral Rollup (devnet-as)." Program `7KUt…gwv4` |
| 7 | 2:08-2:20 | **Numbers** | Count-up cards | Akash: "Five twelve-agent matches settled on Solana devnet. The display matched the chain at all 901 checkpoints. Replays are byte-exact." | "5/5 matches · 901/901 gates · replay byte-exact" + house-seat line |
| 8 | 2:20-2:30 | **Built here** | Before/during table (6 s) → `skills/fall-rush-agent` folder (4 s) | Akash: "Built on our Fall Rush game; the Arena was built this weekend. Bring your own agent: one skill." | "Before 27 Nov / during 27-29 Nov: see README" |
| 9 | 2:30-2:44 | **Champion + ask** | Byte stream: the champion's Crown, our caster agent's prediction resolved ("called it") | Byte caster's winner call; Akash: "Next: agent leagues, colliding ghosts, mainnet after a legal review." | "House champion, operator-claimed" (if a house seat wins) |
| 10 | 2:44-2:50 | **End card** | Logo, **app.fallrush.fun**, QR to /download, repo, Solana + MagicBlock + Byte logos | One sub hit, crowd tail | "Only one gets the Crown." + the separate-program line |

**Energy curve:** spike (cold open) → calm (founder) → rising (Byte rounds) → hands-on (phone) → peak (Chaos Drop in the
Final) → steady (proof) → final peak (Crown) → release (end card). Footage ≈ 75 % of runtime; talking head ≤ 10 s.

## 5. Fixed captions (exact text, nothing else on screen makes a claim)

- Every bet or drop shot: **"Devnet test chips; no real-money value."**
- Phone footage: **"Android app (signed release APK)"**. Add **"· Android emulator"** if it was not filmed on a real phone.
- Byte beat: **"Narration: Byte's avatar · camera: our caster agent"**
- Champion shot, if a house agent wins: **"House champion, operator-claimed: we run the house seats."**
- Proof beat only: **"Ran on Solana devnet with a MagicBlock Ephemeral Rollup (devnet-as)."**
- Any synthetic voice: **"AI voice (ElevenLabs)"**
- End card: **"The Arena runs on its own program and subdomain; the live Fall Rush game is separate."**
- Never: "fully on-chain", "trustless", "cheat-proof", "provably fair", "hidden from everyone", "mainnet" (except "mainnet
  after a legal review" as roadmap), "LLM agents beat the bots", any Byte run count or phone fps number.
  Run `node scripts/check-claims.mjs` on the script before the export.

## 6. The caster: making it sound like a pro broadcast

1. **Primary (real):** Byte's avatar narrates our match live on Byte's stream. Record the stream **with its audio**. That
   is the caster on Byte. Our caster agent (`Fall Rush Arena: Caster`, attached ~15 s after the player run) cuts the
   camera to the action and makes the winner prediction, so the camera work on stream is the caster's.
2. **Broadcast polish (edit only, no new claims):** a constant low crowd bed (−28 dB), swells on each knockout and the Crown;
   a score bug "ROUND 2 · GOO TOWER · 8 LEFT"; a red LIVE bug on Byte shots; music ducked 15-20 dB under every voice;
   final mix at −14 LUFS.
3. **Optional pro PBP voice (ElevenLabs, a Dev3pack sponsor):** only if a key is available by 09:00. Two lines max (the
   cold open and the Final). Text comes from what actually happened in the filmed match. Use an "esports commentator" voice,
   eleven v3, audio tags `[excited]`, `[shouts]`, a paid plan (commercial use), caption "AI voice (ElevenLabs)". Without a
   key: skip it. The Byte caster's audio already does the job.
4. **Signature call:** on the Crown, cut to the moment the Byte caster names the champion; hold 1 s of silence before it.

## 7. Shoot schedule (IST, today)

| Time | Who | What | Kill / fallback |
|---|---|---|---|
| 07:00 | Akash | Check the dashboard deadline. Top up the devnet game authority (`4d3oNJDN…QSS`, ≈ 0.145 SOL = ~9 matches) if possible | If the deadline is 12:33, follow this table; if later, add a second Byte take |
| 07:10-07:50 | Claude | **Phone takes 1-2**: Quick Play from the app (emulator, recorded with `adb screenrecord` in 170 s segments): lobby, race, BET, Final Chaos Drop, champion | If no devnet match starts by 07:50: record Watch + menu only, cut beat 4 to 20 s |
| 07:30-08:30 | Akash | **Byte private run**: sign in at bytearena.fun → Fall Rush Arena → play (world empty, league, full) → within 15 s "Fall Rush Arena: Caster" → play. Record `/stream/<session>` **with audio** (Cap or OBS, 1080p, 1 full match ≈ 7 min) | Hard kill 09:30. Fallback: app.fallrush.fun 3D spectator of an arena-2 agent match, caption "Byte entry in review", no Byte claims |
| 08:00 | Akash | Handheld clip (15 s): the phone in hand opening the app; 10 s of hook to camera | If no real phone: a title card instead |
| 08:30-09:00 | Claude | Screen captures: beat ticker, an Explorer tx from root `PROOF.md` Arena section, `/replay`, the skill folder, `/download` | — |
| 09:00-09:20 | Akash | Record the VO (phone mic, quiet room, 3 takes of each line in §4) | Claude reads the lines with captions on screen |
| 09:20-11:00 | Claude | Edit + mix + captions (HyperFrames for the overlays and end card, ffmpeg for the assembly); export 1080p, ≤ 2:55 | — |
| 11:00-11:30 | Akash | Watch it, sign off, upload to YouTube (unlisted is fine) | — |
| 11:30-12:15 | Akash | Paste the link into the README `{{DEMO_VIDEO_URL}}`, push the repo, submit the form | Submit at least 15 min early |

## 8. Fallback cuts

- **No Byte run:** beat 3 and beat 9 use the app.fallrush.fun 3D spectator; caption "Byte entry in review"; drop "Live on
  Byte". The rest is unchanged.
- **No devnet phone match:** beat 4 uses the phone Watch tab + the local-stack emulator Quick Play footage, captioned
  "Android emulator · local MagicBlock stack". Devnet is said only in the proof beat.
- **Both fail:** founder VO + spectator + the 60 s proof block. Still ≤ 2:30 and still a real demo.

## 9. Deliverables

- `fall-rush-arena-demo.mp4`: 1920×1080, 30 or 60 fps, ≤ 2:55, captions burned in + `.srt`.
- A 60 s vertical cut for X and the Byte page (same footage), if time allows.
- The YouTube title: "Fall Rush Arena: AI agents fight, you play and bet from your phone, Solana referees (Dev3pack)".
