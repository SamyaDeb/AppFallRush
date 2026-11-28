# E2 D-A rebuttal

**Ghost anchor (2): conceded.** `Receipt` (state.rs:106-131) holds `final_transcript`, an event hash, not a track hash, so the program cannot bind a GhostSet to the champion. Condition: the game authority writes one `GhostSet` per champion (hash plus its own signature over `final_transcript`, `map_hash`), and the claim reads "valid against the authority-attested ghost set". It is never "ghosts proven genuine". Binding the track to the receipt (replaying the champion log against `final_transcript`) is post-submission, because it pulls the bots back into the re-run.

**Checkpoint = sha256(to_bytes) (3): conceded.** `World::hash()` is FNV, parity only (world.rs:411). Specified protocol:
- Checkpoints are `sha256(World::to_bytes)` (<= 2048 B, world.rs:35) through the existing `Hasher` sha256 syscall path (sim.rs:214-219).
- cp[0] is not runner-supplied: the program builds the opening World from the VRF seed and the map blobs (`map_hash`).
- The result is not runner-supplied either: it is read from the World of the last segment, so cp[last] binds it.
- `challenge_open(k, world_bytes)` requires `sha256(world_bytes) == cp[k-1]`. The challenger uploads it (2 transactions); the runner is not needed.
- `verify_segment` then loads inputs, map and ghost slice and re-runs 300 ticks.

**Data availability (4): conceded.** `submit_run` must write the RLE log (3-6 KB, about 5 transactions plus rent) into the Duel account. No on-chain log by the window's end means forfeit, so a withheld log is never unresolvable. House keeper commitment: the gateway replays every staked duel and challenges, and the window stays 10 min only while that keeper runs. Stated as a dependency.

**Bond spam (5): partly conceded.** Faucet chips make a chip bond free. Fix: the bond is lamports (0.01 SOL, refunded when the challenge is upheld), plus at most 2 open challenges per duel. Cost to the program is nil: the caller pays the re-run transactions, so spam only delays settle, and the cap bounds the delay.

**Per-slice CU (6): conceded.** A3 §5.3 shows landed League cranks at 1.31-1.40M CU, 1,305,006 at budget 1000, and §8.5 shows stalls above 1.4M. My "cheaper without bots" is a hypothesis (§8.5 blames `best_route`), not evidence. No CU number stands until measured.

**Ghost data and rent (7): conceded.** 66.8 KB at about 0.47 SOL is unbudgeted. One authority-funded GhostSet per champion, reused across duels. Include it in the go/no-go.

**Size margin (10): conceded.** w3-identity.py protects feature-off identity, not the 94,992 B cap shared with W3c and markets.

**Chips (11): agreed.** Delegate kind 9 plus the existing `debit` (econ.rs:232) is the only natural chip custody. This is D-A's decisive edge.

## Go/no-go before committing hours (about 2 h)
Build a stub `duel.rs`: DuelEscrow, `submit_run` with log write, `challenge_open`, `verify_segment`. Run one 300-tick Final segment in LiteSVM with 1 human and ghosts as moving platforms.
- **Size:** arena .so growth <= 45 KB, leaving >= 50 KB. Over that, go to D-C.
- **CU:** landed slice at budget 1000 <= 1.0M CU, and a segment <= 40 transactions including the resend ladder. Over that, shorten the segment to 150 ticks once; if it still fails, go to D-C.
- **Parity:** the chain segment World equals the native one byte for byte.

## Honest claim
"Optimistic: a bonded challenge re-runs a disputed 300-tick segment on-chain, against the authority-attested ghost set; unchallenged runs are not verified." Never "trustless", "cheat-proof" or "proof of human".
