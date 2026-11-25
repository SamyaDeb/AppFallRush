Arena intents CU per tick (LiteSVM 0.9.1, 30 Hz, up to 40 s of RUSH per arm; CU = decode + intents + whole step + encode, one tx per tick)

| map | players (agents) | arm | ticks | beats | CU p50 | CU p95 | CU max | parity |
|---|---|---|---|---|---|---|---|---|
| BlockPartyDash | 12 (6) | auto | 1200 | 22 | 892019 | 1054899 | 1635623 | OK |
| BlockPartyDash | 12 (6) | intents | 1200 | 18 | 915710 | 1076840 | 1971796 | OK |
| GooTower | 12 (6) | auto | 1200 | 38 | 535484 | 712928 | 929456 | OK |
| GooTower | 12 (6) | intents | 1200 | 32 | 490167 | 733359 | 977848 | OK |
| StarScramble | 12 (6) | auto | 1200 | 5 | 433856 | 577580 | 831130 | OK |
| StarScramble | 12 (6) | intents | 1200 | 5 | 537218 | 789069 | 978775 | OK |
| CrumbleShelf | 12 (6) | auto | 1200 | 20 | 388006 | 793321 | 1330461 | OK |
| CrumbleShelf | 12 (6) | intents | 1200 | 20 | 388932 | 737916 | 1398931 | OK |
| CrumbleShelf | 3 (3) | auto | 1200 | 20 | 136084 | 218285 | 270459 | OK |
| CrumbleShelf | 3 (3) | intents | 1200 | 20 | 141335 | 207527 | 278600 | OK |

Final, 3 agent seats with intents: worst tick 278600 CU (doc 03 §6.5 bar: ≤ 300,000).
