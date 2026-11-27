# Chaos.NaCl (vendored subset: Ed25519 + SHA-512)

- Source: https://github.com/CodesInChaos/Chaos.NaCl at `2c861348dc45369508e718aa08611c53b53553db` (2014-05-07), unmodified.
- License: public domain (the repo's License.txt).
- Why (MD-01 / MD-02): managed Ed25519 for the phone's session key under IL2CPP, without BouncyCastle (IL2CPP clash,
  Solana.Unity-SDK #257). Used by Mobile/Wallet only.
- A11 S11 (review 2026-11-27): signing is checked against RFC 8032 §7.1 vectors (`Mobile/Tests/MobileSecurityTests.cs`).
  `Ed25519.Verify` has no canonical-S / small-order checks: app code must not use it (a test enforces this); the phone
  only signs, and verification happens on the relay (node:crypto) and on chain. The stray `replace regex.txt` was removed.
