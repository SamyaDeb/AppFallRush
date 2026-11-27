use arena_gateway::commit::{commitment, opens, MatchKeys, SaltKey};

const M: MatchKeys = MatchKeys { arena: [8; 32], match_: [9; 32] };

#[test]
fn golden_commitment_and_salt() {
    // program-gated.md v1 §3. Golden values computed independently with Python hashlib + hmac (111-byte preimage).
    let k = SaltKey::for_tests(7);
    let salt = k.salt(&M, 3, 17);
    assert_eq!(hex::encode(salt), "1341c8677931b05cc402e98c60d7d738");
    assert_eq!(hex::encode(commitment(&M, 3, 17, [30, 1], &salt)), "cb0ad54a1ed59b3d9e9ffd940c1ee8d8b2e71605e6fcda77a6ae463d2709c54c");
}

#[test]
fn commitment_binds_arena_match_slot_beat_record_salt() {
    let k = SaltKey::for_tests(1);
    let s = k.salt(&M, 2, 4);
    let c = commitment(&M, 2, 4, [32, 5], &s);
    assert!(opens(&c, &M, 2, 4, [32, 5], &s));
    assert!(!opens(&c, &M, 2, 5, [32, 5], &s), "another beat");
    assert!(!opens(&c, &M, 3, 4, [32, 5], &s), "another slot");
    assert!(!opens(&c, &MatchKeys { arena: [8; 32], match_: [6; 32] }, 2, 4, [32, 5], &s), "another match");
    assert!(!opens(&c, &MatchKeys { arena: [6; 32], match_: [9; 32] }, 2, 4, [32, 5], &s), "another arena");
    assert!(!opens(&c, &M, 2, 4, [32, 6], &s), "another record");
    assert!(!opens(&c, &M, 2, 4, [32, 5], &k.salt(&M, 2, 5)), "another salt");
    assert_ne!(k.salt(&M, 2, 4), SaltKey::for_tests(2).salt(&M, 2, 4), "salt depends on the key");
}

#[test]
fn salt_key_never_prints() {
    let k = SaltKey::from_hex(&"ab".repeat(32)).unwrap();
    assert_eq!(format!("{k:?}"), "SaltKey(***)");
    let e = SaltKey::from_hex("not-hex-and-a-secret-value").unwrap_err();
    assert!(!e.contains("secret-value"), "the bad value must not be echoed");
}
