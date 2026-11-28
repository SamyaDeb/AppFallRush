# G1 red team vs O2 (one configured house claim pubkey)

1. **MAJOR - "gateway breach yields the pubkey only" is false for integrity.** The pubkey file controls who can claim every future house Crown. Editing it or the env path redirects all new Crowns, and chain cannot tell (gate.rs:382 stores whatever is passed; claim_crown vault.rs:293 trusts `wallets[slot]`). Neutralise: root-owned 0400 file, pubkey pinned in a CP doc, startup compares to the pin.

2. **MAJOR - the shared key collides with human join.** lib.rs:561 (`!a.wallets.contains(&wallet)`) rejects a human whose wallet equals the house key. An operator wallet that also plays is locked out of arenas holding house seats. join_agent (gate.rs:358-396) has no uniqueness check, so 12 shared seats work. Neutralise: dedicated claim-only wallet, never a play wallet; add the two-seat shared-key test.

3. **MAJOR - disclosure (doc 16, CP-02/03).** 16-SUBMISSION.md:8 says the program "crowns the champion ... mints the Crown". Under O2 the operator's bots win Crowns only the operator can claim (O3's wash-trade point stands), with no per-persona attribution (O1 has it). Neutralise: Byte/Mobile label "house champion, operator-claimed", a CP-02 addendum, and no wording implying third-party winners.

4. **MAJOR - the gate and local R5 are not costed.** scripts/a4-r5.sh:57-64 generates only seat-master and crank payer. R5 needs a throwaway claim keypair generated in scratch (never ~/.config/fall-rush), with its pubkey file written into gateway.env. The gate itself (Crown owner = vault PDA) needs no funded wallet. An actual claim needs the private key plus a funded claimant, and no claim script exists in tools/arena-bridge/r5. Neutralise: scope the claim script, make the harness generate the key, and assert VAULT.

5. **MINOR - restart drift and WAL resume.** bridge.ts:250-257 overwrites the WAL seats with the incoming spec when `rec` exists, whereas replay (:902) uses the WAL. A gateway restart with a changed env mid-create can yield mixed keys inside one match (already-seated slots are skipped on chain). Logging 8 characters of the key at startup does not catch it. Neutralise: refuse a create whose seats differ from the WAL, and rotate only between matches.

6. **MINOR - key loss strands Crowns.** Only that key can authorise the claim, and CP-02 ruled out an authority recovery ix. Neutralise: sweep after every settle, back up the wallet, and claim before rotating.

7. **MINOR - zero or default key.** A configured `1111...` pubkey equals `Pubkey::default()`, so on_receipt (vault.rs:104-115) silently keeps NO_CROWN. Neutralise: reject at config parse, and assert VAULT in the harness.

8. **MINOR - advocate citations.** Right: arena.rs:433, config.rs:76/103, bridge.rs:156, bridge.ts:176-179/256/333/902, mock.rs:240, mod.rs:34. Off: on_receipt is vault.rs:104-115 (not 111-117); on_join is :92-100; the wallet store is gate.rs:382 (not ~378). "All 12 seats" holds only under `ARENA_SEAT_FILL=house`; Kind::Bot seats are not agents (roster.rs:23-25).

9. **No replay or griefing found.** claim_message (vault.rs:236) binds program, cluster, arena, match, asset and claimant; CLAIMED is set after the transfer. Pre-funding the Crown PDA is swept (review L4).

**Verdict:** O2 works with no program change. It should lead only if items 1, 2 and 4 are conditions of adoption.
