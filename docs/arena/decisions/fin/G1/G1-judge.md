# G1 judge: claim key for house seats

## Code spot-check
- vault.rs `on_join`/`on_receipt`/`claim_crown` (:92-118, :293-340) already accept a claim key with a callsign, set VAULT and verify its Ed25519 signature. No program change is needed.
- `join_agent` (gate.rs:358-397) checks that seat keys are unique, not wallets. Human join (lib.rs:561) rejects a wallet already in `wallets`.
- The gateway has no `ARENA_SEAT_MASTER`; only the bridge holds it. arena.rs:433 always sends `claim_key: None`.
- bridge.ts:250-257: after a restart, the incoming spec's seats overwrite the WAL seats.

## Scores

| | Sec ×3 | Det ×3 | Sched ×2 | User ×2 | Rev ×1 | **Total** |
|---|---|---|---|---|---|---|
| O1 per-persona HKDF | 3 | 5 | 3 | 4 | 4 | **42** |
| O2 one pubkey | 4 | 4 | 4 | 4 | 5 | **45** |
| O3 defer | 3 | 5 | 4 | 2 | 5 | **41** |

- **O1:** every claim needs the seat master on the claiming machine, so a master leak exposes both seats and Crowns. It also needs a new bridge field or route.
- **O2:** claim authority sits in a separate wallet. It scores 4 on determinism because the key can change between restarts until the WAL check below is added.
- **O3:** misses the Phase B gate, and its fallback match still needs a gateway change.

## Recommendation: O2, adopted only if all of these hold
- [ ] `ARENA_HOUSE_CLAIM_PUBKEY_FILE`: a 32-byte key. Startup rejects the all-zero key, and errors name the variable, never the value.
- [ ] `ARENA_HOUSE_CLAIM_PIN` and a CP-02 addendum hold the pubkey. On devnet/prod, startup refuses to run when the file and the pin differ, and logs the full pubkey.
- [ ] The file is 0400 and outside the repo. The key belongs to a dedicated claim-only wallet, never a play, crank or authority key.
- [ ] arena.rs:433: only `Kind::House` seats get the key. Mock tests: two house seats share one key, and a house champion yields VAULT.
- [ ] Bridge refuses a create whose `seats` differ from the WAL record. Test: restart mid-create with a changed key.
- [ ] `a4-r5.sh` generates a throwaway claim keypair in the scratch directory (never `~/.config/fall-rush`). The harness asserts VAULT and that the vault PDA owns the Crown.
- [ ] One real `claim_crown` run via an r5 claim script.
- [ ] Docs: CP-02 addendum ("house Crowns are claimable only by the operator"), a qualifier on 16-SUBMISSION.md:8, and the Byte/Mobile label "house champion, operator-claimed". Runbook: back up the wallet and sweep after each settle.

## Best surviving objection
O3: "the house wins itself a trophy", which amounts to wash-trading the Crown. Answer: the same is true of O1. Disclosed under CP-02 model A, it is honest. It is the only way to test "the vault PDA owns the Crown" on R5 matches, which are mostly house seats. And it is reversible: unset the variable and later house wins go back to NO_CROWN.

## Claims found wrong
- O2: the gateway does not hold O1's master; the bridge does.
- Red team item 1: redirecting Crowns is not specific to O2. A compromised gateway can already set any `claim_key` in `seats` (bridge.ts:176-179), under every option.
- O3 says "nothing touches the gateway or bridge". Its own keyed-seat gate match needs arena.rs:433 changed. Its "cannot be unminted" claim is also wrong: Crowns go to the vault PDA, and stopping future mints is one env change.
- O1's "~3-4 h" leaves out the bridge contract change, the WAL fix and claim tooling that needs the master.
