Arena intents CU per tick (LiteSVM 0.9.1, 30 Hz, up to 40 s of RUSH per arm; CU = decode + intents + whole step + encode, one tx per tick)

| map | players (agents) | arm | ticks | beats | CU p50 | CU p95 | CU max | parity |
|---|---|---|---|---|---|---|---|---|
| BlockPartyDash | 12 (6) | auto | 1200 | 18 | 906541 | 1039602 | 1848613 | OK |
| BlockPartyDash | 12 (6) | intents | 1200 | 16 | 933061 | 1072485 | 2005868 | OK |
| GooTower | 12 (6) | auto | 1200 | 38 | 535167 | 712604 | 929131 | OK |
| GooTower | 12 (6) | intents | 1200 | 34 | 518172 | 724935 | 984188 | OK |
| StarScramble | 12 (6) | auto | 1200 | 5 | 427097 | 568660 | 825404 | OK |
| StarScramble | 12 (6) | intents | 1200 | 5 | 524905 | 763520 | 970988 | OK |
| CrumbleShelf | 12 (6) | auto | 1200 | 20 | 387759 | 793081 | 1330221 | OK |
| CrumbleShelf | 12 (6) | intents | 1200 | 20 | 388664 | 737658 | 1398671 | OK |
| CrumbleShelf | 3 (3) | auto | 1200 | 20 | 136024 | 218225 | 270399 | OK |
| CrumbleShelf | 3 (3) | intents | 1200 | 20 | 141271 | 207458 | 278536 | OK |

Final, 3 agent seats with intents: worst tick 278536 CU (doc 03 §6.5 bar: ≤ 300,000).
