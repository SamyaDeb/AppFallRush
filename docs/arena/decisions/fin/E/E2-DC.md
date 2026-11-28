# E2 advocate: D-C (optimistic, off-chain re-run, challenge window; or defer and settle off)

**Position.** Ship the Duel as a relay-signed result with a challenge window. The relay re-runs the log in rush-core (WASM, the same crate as the phone's FFI build) and posts a signed result. Escrow is devnet chips held by the gateway. A challenge is a public replay from the published log hash. If even that slips, M4 ships with "settle off", said so.

**Evidence.**
- Schedule (doc 19): Phase E is 8-12 h, the Duel program has "no owner yet", and ghost bodies have not started. MD-22 says M4 is blocked outside mobile. A five-instruction program plus escrow PDAs and LiteSVM tests is the largest unowned item on the path to M4 and the 1:50 demo shot, and Phase F wants the .so final for the A6 plan.
- Size: the arena .so is 1,405,008 B against a 1,500,000 B cap, leaving 94,992 B, and W3c plus markets are in the same first deploy. An unmeasured Duel spend of that margin risks the shared deploy. D-B escapes the cap but adds a second deploy, audit surface and size budget. D-C adds 0 B, and w3-identity.py is trivially untouched.
- Doc 10 §3 already says "the relay verifies the log in WASM and posts the result". D-C is that path minus the ER chunk re-run. Doc 19 itself names the fallback: non-colliding ghosts, settle off, said so.
- Judging (doc 16): the Solana Mobile checklist asks for a signed APK, MWA / Seed Vault connect, a session key with no popups, a real-phone video, and real users (installs, duels/bets). None needs an on-chain re-run. The 1:50-2:20 shot needs a playable Duel and a visible settlement; a signed receipt screen delivers that.

**Claims that stay true.** "Replayable by anyone from the published log, verified by our relay" (every vector is native = WASM = sBPF = ARM64). Do not say "verified by the program". Devnet chips only. Never "proof of human", "cheat-proof" or "trustless". The doc 16 four-round claims are untouched.

**Costs.** The Duel result is relay-trusted during the window, and the trust model must say so. No on-chain proof for Duels. The on-chain verifier is deferred, not removed.

**Risks.** A compromised relay could sign a false result. Mitigations: devnet chips, a capped escrow, a short window, the log hash published before settlement, a public verifier CLI. Judges may read it as "off-chain"; the honest label and a replay-hash demo answer that.

**Objections and answers.**
1. *"The spec says verify on-chain."* Doc 10 puts relay WASM verification first. Chips carry no value, so the staked class that needs ER re-runs does not exist yet. The log format and 300-tick hashes are kept, so D-A can be added later.
2. *"Determinism and correctness (x3 each) favour on-chain."* D-C changes no rush-core or program code, so determinism cannot regress. D-A in 8-12 h risks untested sBPF segment budgets and escrow bugs.
3. *"The relay can cheat."* True and disclosed; replayable logs make cheating detectable, which is the honest claim.
4. *"Reversibility."* D-C is the most reversible: a later verifier invalidates no issued duel.

**Recommendation.** D-C now, labelled "optimistic, relay-verified, on-chain re-run after submission"; D-A only if Phase E finishes early with the .so margin measured.
