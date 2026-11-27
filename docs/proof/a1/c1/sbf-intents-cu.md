Arena intents CU per tick (LiteSVM 0.9.1, 30 Hz, up to 40 s of RUSH per arm; CU = decode + intents + whole step + encode, one tx per tick)

| map | players (agents) | arm | ticks | beats | CU p50 | CU p95 | CU max | parity |
|---|---|---|---|---|---|---|---|---|
| BlockPartyDash | 12 (6) | auto | 1200 | 22 | 873354 | 996047 | 1083721 | OK |
| BlockPartyDash | 12 (6) | intents | 1200 | 18 | 896691 | 1037841 | 1101760 | OK |
| GooTower | 12 (6) | auto | 1200 | 38 | 520184 | 685339 | 850201 | OK |
| GooTower | 12 (6) | intents | 1200 | 32 | 473804 | 709613 | 812343 | OK |
| StarScramble | 12 (6) | auto | 1200 | 5 | 418112 | 558105 | 811011 | OK |
| StarScramble | 12 (6) | intents | 1200 | 5 | 521350 | 776671 | 958251 | OK |
| CrumbleShelf | 12 (6) | auto | 1200 | 20 | 388138 | 793310 | 1330450 | OK |
| CrumbleShelf | 12 (6) | intents | 1200 | 20 | 389659 | 737905 | 1398920 | OK |
| CrumbleShelf | 3 (3) | auto | 1200 | 20 | 136082 | 218283 | 270457 | OK |
| CrumbleShelf | 3 (3) | intents | 1200 | 20 | 140984 | 207337 | 278598 | OK |

Final, 3 agent seats with intents: worst tick 278598 CU (doc 03 §6.5 bar: ≤ 300,000).
