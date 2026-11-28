# FIN debate G1: claim keys for house seats (within CP-02 model A)

Repo: /Users/samya/Downloads/fall-rush-arena (branch arena, read-only for you).

Question: house seats (gateway `Kind::House`, created in services/arena-gateway/src/roster.rs:61-84) are joined with
`claim_key: None` (services/arena-gateway/src/arena.rs:432-434), so a W3c receipt for a house champion is always
NO_CROWN (docs/proof/A4-bridge.md §9.5 G1). The Phase B gate requires every settled match to mint the Crown to the
ArenaVault PDA, and R5 matches are mostly house seats. What claim key should a house seat carry?

Constraints (non-negotiable):
- CP-02 decided: Crown is minted to the vault PDA + a record in the Match receipt; model A = authority-bound claim key,
  disclosed (docs/arena/decisions/CP-DECISIONS.md CP-02, CP-03). `join_agent` refuses wallet!=0 with a zero callsign.
- CP-03: seat signing keys = HKDF-SHA256 from a 32-byte seat master (ARENA_SEAT_MASTER, 0600 file outside the repo);
  seats hold no SOL. Secrets never in the repo, logs, or images; keys never stored in the repo.
- Program `claim_crown` (programs/fall_rush, vault code) decides who can claim: read it.
- Determinism and the live build are unaffected by a gateway/bridge-only change; a program change is costly
  (re-run gated + identity suites, .so size ≤ 1,500,000 B).
- Honest claims: custodial house seats are disclosed.

Options:
- O1: per-persona house claim key derived from the seat master (HKDF, distinct label e.g.
  "fallrush-arena-house-claim-v1", info = persona id), stable across matches; operator re-derives to claim.
- O2: one configured house claim pubkey for all house seats (env var -> path of a pubkey file of an operator wallet).
- O3: do nothing / defer: house champions stay NO_CROWN; change the gate to "Crown when an agent with a claim key wins"
  and give outside agents claim keys only.

Scoring (judge): correctness/security x3, determinism x3, schedule fit x2, user value for Byte+Mobile judging x2,
reversibility x1.
