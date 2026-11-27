//! Saved state and resume after a restart (doc 04 §9): a driver is killed mid-match; a fresh gateway resumes from the
//! state dir against the same chain and finishes the match to the same hashes as an uninterrupted run. Covers a crash
//! after `advance` but before the log line (the chain ran a beat the log lacks) and a torn last line.
use arena_gateway::arena::{self, NewWorld, Pacing, Rounds};
use arena_gateway::auth::Secret;
use arena_gateway::chain::mock::MockChain;
use arena_gateway::chain::ChainBridge;
use arena_gateway::commit::SaltKey;
use arena_gateway::config::{Config, SeatFill, DEFAULT_PERSONAS};
use arena_gateway::http::{self, App};
use arena_gateway::roster;
use arena_gateway::sim::{MapSet, Sim};
use arena_gateway::store::Store;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

fn maps() -> Arc<MapSet> {
    Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap())
}

fn pace() -> Pacing {
    Pacing::new(Duration::from_millis(2), false)
}

async fn wait_moves(w: &arena::ArenaWorld, n: u32) {
    let mut rx = w.resolved.subscribe();
    tokio::time::timeout(Duration::from_secs(120), rx.wait_for(|m| *m >= n)).await.expect("moves").unwrap();
}

/// An uninterrupted all-AUTO match with the same seed: the per-beat hashes a resumed match must reach.
fn reference(seed: [u8; 32], agent_mask: u16) -> Vec<u64> {
    let mut sim = Sim::new_match(maps(), arena_gateway::sim::MatchSetup::full(seed, agent_mask));
    let mut v = Vec::new();
    while !sim.done() {
        let (cur, _) = sim.gate(agent_mask, &[None; 12]);
        sim.set_records(cur);
        sim.run_beat(|_, _| {});
        v.push(sim.hash());
    }
    v
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restart_mid_match_resumes_to_the_same_hashes() {
    let dir = std::env::temp_dir().join(format!("arena-gw-restart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::new(&dir).unwrap();
    let maps = maps();
    let chain: Arc<MockChain> = Arc::new(MockChain::new(maps.clone()));
    let salt = Arc::new(SaltKey::for_tests(11));
    let personas: Vec<String> = DEFAULT_PERSONAS.iter().map(|s| s.to_string()).collect();
    let seats = roster::fill(&[], SeatFill::House, 6, &personas);
    let seed = [5u8; 32];
    let w = arena::create(chain.as_ref(), maps.clone(), NewWorld { id: "w-restart".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed) }, 10_000, Some(store.clone())).await.unwrap();
    let id = w.id.clone();
    let agent_mask = w.agent_mask;
    let w_m = w.m;
    let h = tokio::spawn(arena::drive(w.clone(), chain.clone() as Arc<dyn ChainBridge>, salt.clone(), pace()));
    wait_moves(&w, 60).await;
    h.abort(); // the gateway dies
    let _ = h.await;
    drop(w);

    // simulate a crash after advance_beat but before the log write: drop the last saved line; then a torn write
    let log = dir.join(format!("{id}.beats.jsonl"));
    let text = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    // the chain may be one beat past the log already (killed between advance and the log line); keep exactly one
    // beat fewer than the chain ran, the most a crash can lose (the line is written before the next beat opens)
    let ran = chain.read_world(&w_m).await.unwrap().beat as usize;
    assert!(ran >= 60 && (ran == lines.len() || ran == lines.len() + 1), "chain {ran}, log {}", lines.len());
    let saved = ran;
    std::fs::write(&log, lines[..saved - 1].join("\n") + "\n").unwrap();
    std::fs::OpenOptions::new().append(true).open(&log).unwrap().write_all(b"{\"beat\":99,\"start_t").unwrap();

    // a fresh gateway on the same state dir and the same chain
    let app = Arc::new(App {
        cfg: Config::default(),
        maps: maps.clone(),
        chain: chain.clone(),
        salt: salt.clone(),
        service: Secret::new(b"restart-service-token-000000"),
        worlds: Default::default(),
        pacing: pace(),
        store: Some(Store::new(&dir).unwrap()),
        token: Secret::new(b"test-token-secret-0123456789"),
        byte: Default::default(),
        chain_events: None,
    });
    let (ok, bad) = http::resume(&app).await;
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(ok, vec![id.clone()]);
    let w2 = app.worlds.read().unwrap().get(&id).cloned().unwrap();
    assert_eq!(w2.shared.lock().unwrap().moves as usize, saved, "the beat the log lacked was recovered from the chain");
    let total = reference(seed, agent_mask);
    wait_moves(&w2, total.len() as u32).await;
    {
        let sh = w2.shared.lock().unwrap();
        let got: Vec<u64> = sh.log.iter().map(|r| r.hash).collect();
        assert_eq!(got, total, "resumed match = uninterrupted match, every beat");
        assert!(sh.log.iter().all(|r| r.verified), "every beat verified against the chain");
        assert_eq!(sh.p0, 0);
    }
    let cw = chain.read_world(&w2.m).await.unwrap();
    let mut b = vec![0u8; 4096];
    let n = w2.shared.lock().unwrap().world.to_bytes(&mut b);
    assert_eq!(cw.bytes, b[..n].to_vec(), "final World = the chain's");
    // the finished world is not resumed again, and the state holds no secret material
    for _ in 0..100 {
        if dir.join(format!("{id}.done")).exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(Store::new(&dir).unwrap().load_open().is_empty());
    let salt_hex = hex::encode([11u8; 32]);
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let t = std::fs::read_to_string(e.path()).unwrap_or_default();
        assert!(!t.contains(&salt_hex) && !t.contains("restart-service-token"), "{} holds secret material", e.path().display());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
