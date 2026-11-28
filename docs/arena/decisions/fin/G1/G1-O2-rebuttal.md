# O2 rebuttal to the G1 red team

1. **Integrity of the pubkey file: concede in part.** My "pubkey only" line covered theft, not redirection. A gateway host breach can redirect future Crowns; it cannot take any Crown already claimed or any private key. Conditions of adoption: the file is 0400, outside the repo; the expected pubkey is pinned in a CP-02 addendum and in the harness; startup logs the full pubkey (it is public) and refuses to run in devnet/prod mode when it differs from the pin (an `ARENA_HOUSE_CLAIM_PIN` compare). A mock-chain test covers a mismatch. O1 has the same exposure (a gateway that controls the label or master).

2. **Collision with human join: concede, neutralised.** lib.rs:561 does reject a human whose wallet equals a stored wallet. Condition: the claim wallet is dedicated and claim-only, never a play wallet, with a doc line in the runbook. Add the two-seat shared-key test in the mock, and a startup check that the key is not any configured crank, seat-master-derived or operator play key.

3. **Disclosure: concede, doc condition.** Byte and Mobile label these as "house champion, operator-claimed". A CP-02 addendum says house Crowns are claimable only by the operator, and 16-SUBMISSION.md:8 gets a qualifier. The receipt already carries the callsign `house-<persona>` (id16 per slot), so attribution per persona exists in O2. O1 adds only per-persona claim keys. The wash-trade point is equal under O1, since the operator derives those keys too.

4. **Gate and R5 cost: concede, costed.** Add about 1 h: an a4-r5.sh step generating a throwaway claim keypair in the scratch dir (never ~/.config/fall-rush), writing its pubkey file into gateway.env; the harness asserts VAULT flag and Crown owner = vault PDA. A real claim script (Ed25519 precompile + `claim_crown`, funded claimant) is about 1.5 h more and can follow the gate, as under O1. Revised total about 4-5 h, still no program change.

5. **WAL drift: neutralise.** bridge.ts:250-257 overwrite on an existing `rec` is a real gap. Condition: the bridge rejects a create whose seats differ from the WAL (or the gateway reads the keys from the WAL on resume); rotate only between matches. Test: restart with a changed env mid-create.

6. **Key loss: concede, operational.** Sweep after every settle, back up the wallet, claim before rotating. Matches the CP-02 stance (no recovery ix).

7. **Zero key: concede.** Reject the all-zero key at config parse, and the harness asserts VAULT.

8. **Citations: accepted.** The corrected lines are on_receipt vault.rs:104-115, on_join :92-100, wallet store gate.rs:382. "12 seats" applies only under `ARENA_SEAT_FILL=house`; bots are not agents.

9. **No replay or griefing: agreed.**

**Net:** O2 stands if items 1, 2, 4, 5 and 7 are adopted as conditions. The total is 4-5 h, gateway and bridge only.
