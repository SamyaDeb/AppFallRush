//! FIN-01 (G1): house seats carry the configured claim key so a house champion's Crown goes to the ArenaVault;
//! the key file is checked (public key only, not group/other-writable, not all-zero, pinned on a real chain).
use arena_gateway::arena::{self, seat_specs, NewWorld};
use arena_gateway::chain::mock::MockChain;
use arena_gateway::config::{house_claim, SeatFill, DEFAULT_PERSONAS};
use arena_gateway::roster::{agent_mask, fill, Joined, Kind};
use arena_gateway::arena::Rounds;
use arena_gateway::sim::MapSet;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

const KEY: [u8; 32] = [7u8; 32];

fn personas() -> Vec<String> {
    DEFAULT_PERSONAS.iter().map(|s| s.to_string()).collect()
}
fn joined(n: usize) -> Vec<Joined> {
    (0..n).map(|i| Joined { id: format!("byte-{i:03x}"), name: format!("Byte {i}"), kind: Kind::Byte }).collect()
}
/// A temp dir removed when dropped.
struct Tmp(std::path::PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tmp() -> Tmp {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let d = std::env::temp_dir().join(format!("g1-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}
fn key_file(t: &Tmp, text: &str, mode: u32) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static K: AtomicU64 = AtomicU64::new(0);
    let p = t.0.join(format!("k{}.pub", K.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&p, text).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
    p
}
fn b58(k: &[u8]) -> String {
    arena_gateway::auth::bs58(k)
}

#[test]
fn house_seats_carry_the_claim_key_outside_agents_and_bots_do_not() {
    let seats = fill(&joined(2), SeatFill::Mixed, 6, &personas());
    let mask = agent_mask(&seats);
    let specs = seat_specs(&seats, mask, Some(KEY));
    assert_eq!(specs.len(), 6, "agent seats only (bots are not joined)");
    for s in &specs {
        let seat = &seats[s.slot as usize];
        assert!(s.callsign.is_some(), "every agent seat has its callsign");
        match seat.kind {
            Kind::House => assert_eq!(s.claim_key, Some(KEY), "{}", seat.id),
            _ => assert_eq!(s.claim_key, None, "{}: outside agents bring their own key later", seat.id),
        }
    }
    // several house seats share the one key (the program checks seat-key uniqueness, not wallets: gate.rs join_agent)
    assert_eq!(specs.iter().filter(|s| s.claim_key == Some(KEY)).count(), 4);
    // unset: nobody carries a key (today's behaviour)
    assert!(seat_specs(&seats, mask, None).iter().all(|s| s.claim_key.is_none()));
}

#[tokio::test(flavor = "current_thread")]
async fn create_with_sends_the_house_claim_key_to_the_chain() {
    let maps = Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap());
    let chain = MockChain::new(maps.clone());
    let seats = fill(&joined(1), SeatFill::House, 6, &personas());
    let n = NewWorld { id: "w-g1".into(), format: "league".into(), rounds: Rounds::Full, seats: seats.clone(), seed: Some([1u8; 32]) };
    arena::create_with(&chain, maps, n, 10_000, None, Some(KEY)).await.unwrap();
    let spec = chain.created.lock().unwrap()[0].clone();
    assert_eq!(spec.seats.len(), 12);
    assert_eq!(spec.seats.iter().filter(|s| s.claim_key == Some(KEY)).count(), 11, "the 11 house seats");
    assert_eq!(spec.seats.iter().find(|s| s.slot == 0).unwrap().claim_key, None, "the joined Byte agent");
}

#[test]
fn key_file_checks() {
    let t = tmp();
    let good = b58(&KEY);
    // ok: mock chain without a pin; real chain with the matching pin; 0400 and 0600
    assert_eq!(house_claim(&key_file(&t, &format!("{good}\n"), 0o400), None, false).unwrap(), KEY);
    assert_eq!(house_claim(&key_file(&t, &good, 0o600), Some(&good), true).unwrap(), KEY);
    let err = |r: Result<[u8; 32], String>| r.unwrap_err();
    // a real chain needs the pin, and a different pin stops the gateway (on the mock too)
    assert!(err(house_claim(&key_file(&t, &good, 0o400), None, true)).contains("ARENA_HOUSE_CLAIM_PIN"));
    let other = b58(&[8u8; 32]);
    for real in [true, false] {
        let e = err(house_claim(&key_file(&t, &good, 0o400), Some(&other), real));
        assert!(e.contains("does not hold") && !e.contains(&good) && !e.contains(&other), "names the variable, never a value: {e}");
    }
    // any group / other bit: whoever can edit it redirects later Crowns
    for mode in [0o620, 0o602, 0o640, 0o604, 0o644] {
        assert!(err(house_claim(&key_file(&t, &good, mode), None, false)).contains("chmod 400"), "{mode:o}");
    }
    // a symlink (even to a good 0400 file) is refused: the file checked must be the file read
    let target = key_file(&t, &good, 0o400);
    let link = t.0.join("link.pub");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(err(house_claim(&link, None, false)).contains("symlink"));
    // a directory is not a key file
    let dir = t.0.join("d");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(err(house_claim(&dir, None, false)).contains("regular file"));
    // the all-zero key reads as "no claim key" on chain
    assert!(err(house_claim(&key_file(&t, &b58(&[0u8; 32]), 0o400), None, false)).contains("all-zero"));
    // a keypair file (secret bytes) is refused, and its content is not echoed
    let kp = format!("[{}]", vec!["1"; 64].join(","));
    let e = err(house_claim(&key_file(&t, &kp, 0o400), None, false));
    assert!(e.contains("not a keypair") && !e.contains("1,1"), "{e}");
    // not a key / missing file
    assert!(err(house_claim(&key_file(&t, "hello", 0o400), None, false)).contains("base58"));
    assert!(err(house_claim(std::path::Path::new("/nonexistent/g1.pub"), None, false)).contains("cannot be read"));
}

#[test]
fn a_house_seat_whose_id_is_not_a_callsign_gets_no_key() {
    // the program refuses a claim key with a zero callsign (join_agent): no key, and a warning at create
    let seats = vec![arena_gateway::roster::Seat { slot: 0, id: "house-dr.who".into(), name: "Dr Who".into(), kind: Kind::House }];
    let s = seat_specs(&seats, 1, Some(KEY));
    assert_eq!((s[0].claim_key, s[0].callsign.clone()), (None, None));
}

/// The env wiring and the HTTP create path: one test, since it sets process env vars (tests in this binary that read
/// them run here only).
#[tokio::test(flavor = "current_thread")]
async fn from_env_and_the_create_path_carry_the_key() {
    use arena_gateway::arena::Pacing;
    use arena_gateway::auth::Secret;
    use arena_gateway::commit::SaltKey;
    use arena_gateway::config::Config;
    use arena_gateway::http::{start_world_with_id, App, CreateBody};
    let t = tmp();
    let good = b58(&KEY);
    let f = key_file(&t, &good, 0o400);
    // this test is the only one in the binary touching these variables
    std::env::set_var("ARENA_HOUSE_CLAIM_PIN", &good);
    std::env::remove_var("ARENA_HOUSE_CLAIM_PUBKEY_FILE");
    assert!(Config::from_env().unwrap_err().contains("ARENA_HOUSE_CLAIM_PIN is set but"));
    std::env::set_var("ARENA_HOUSE_CLAIM_PUBKEY_FILE", &f);
    let cfg = Config::from_env().unwrap();
    std::env::remove_var("ARENA_HOUSE_CLAIM_PIN");
    std::env::remove_var("ARENA_HOUSE_CLAIM_PUBKEY_FILE");
    assert_eq!(cfg.house_claim, Some(KEY));
    assert_eq!(Config::from_env().unwrap().house_claim, None, "unset: no key");

    let maps = Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap());
    let chain = Arc::new(MockChain::new(maps.clone()));
    let app = Arc::new(App::new(cfg, maps, chain.clone(), SaltKey::for_tests(31), Secret::new(b"g1-test-service-token-000000"), Secret::new(b"g1-test-token-secret-0000000"), Pacing::new(std::time::Duration::from_millis(200), false), None));
    let body: CreateBody = serde_json::from_value(serde_json::json!({"rounds": "final_only", "seed": hex::encode([2u8; 32])})).unwrap();
    start_world_with_id(&app, body, &joined(1), "w-g1-http".into()).await.unwrap();
    let spec = chain.created.lock().unwrap()[0].clone();
    assert_eq!(spec.seats.len(), 3, "final_only joins the three Final seats");
    assert_eq!(spec.seats.iter().filter(|s| s.claim_key == Some(KEY)).count(), 2, "two house seats carry the key");
    assert_eq!(spec.seats.iter().find(|s| s.slot == 0).unwrap().claim_key, None, "the Byte agent does not");
}
