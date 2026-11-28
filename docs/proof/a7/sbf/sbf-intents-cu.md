Arena intents CU per tick (LiteSVM 0.9.1, 30 Hz, up to 40 s of RUSH per arm; CU = decode + intents + whole step + encode, one tx per tick)

| map | players (agents) | arm | ticks | beats | CU p50 | CU p95 | CU max | parity |
|---|---|---|---|---|---|---|---|---|
| BlockPartyDash | 12 (6) | auto | 1200 | 22 | 876110 | 1002573 | 1110059 | OK |
| BlockPartyDash | 12 (6) | intents | 1200 | 18 | 899184 | 1042700 | 1103824 | OK |
| GooTower | 12 (6) | auto | 1200 | 38 | 521926 | 686451 | 851435 | OK |
| GooTower | 12 (6) | intents | 1200 | 32 | 476628 | 710865 | 813723 | OK |
| StarScramble | 12 (6) | auto | 1200 | 5 | 419532 | 559628 | 812954 | OK |
| StarScramble | 12 (6) | intents | 1200 | 5 | 522841 | 777451 | 960326 | OK |
| CrumbleShelf | 12 (6) | auto | 1200 | 20 | 388138 | 793310 | 1330450 | OK |
| CrumbleShelf | 12 (6) | intents | 1200 | 20 | 389807 | 737905 | 1398920 | OK |
| CrumbleShelf | 3 (3) | auto | 1200 | 20 | 136082 | 218283 | 270457 | OK |
| CrumbleShelf | 3 (3) | intents | 1200 | 20 | 141018 | 207400 | 278598 | OK |

Final, 3 agent seats with intents: worst tick 278598 CU (doc 03 §6.5 bar: ≤ 300,000).
