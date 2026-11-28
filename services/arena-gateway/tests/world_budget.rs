//! F-budget: on a real chain every new world costs devnet SOL (A6: ~0.015 SOL per match from the game authority), and
//! `POST /v1/start` is public (Byte runs, or anyone). `ARENA_MAX_LIVE_WORLDS` caps worlds running or in a lobby at
//! once; `ARENA_MAX_NEW_WORLDS_PER_DAY` caps worlds opened in any 24 h. Only opening a NEW lobby is refused (in words,
//! as a finished "late" state, never a stuck lobby); joining an open lobby and casters are never refused. No cap set =
//! no limit (tests, local stacks).
use arena_gateway::arena::Pacing;
use arena_gateway::auth::Secret;
use arena_gateway::chain::mock::MockChain;
use arena_gateway::commit::SaltKey;
use arena_gateway::config::{ByteCfg, Config};
use arena_gateway::http::{router, App};
use arena_gateway::sim::MapSet;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

async fn serve(live: Option<u32>, day: Option<u32>) -> String {
    let maps = Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap());
    let cfg = Config { lobby: Duration::from_secs(60), byte: ByteCfg { max_live_worlds: live, max_new_worlds_per_day: day, ..ByteCfg::default() }, ..Config::default() };
    let app = Arc::new(App::new(cfg, maps.clone(), Arc::new(MockChain::new(maps)), SaltKey::for_tests(13), Secret::new(b"budget-test-service-token-00"), Secret::new(b"budget-test-token-secret-000"), Pacing::new(Duration::from_millis(3_000), false), None));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, router(app)).await.unwrap() });
    base
}

async fn start(base: &str, body: Value) -> Value {
    reqwest::Client::new().post(format!("{base}/v1/start")).json(&body).send().await.unwrap().json().await.unwrap()
}

fn refused(r: &Value) -> bool {
    r["state"]["status"] == "finished" && r["state"]["error"].as_str().is_some_and(|e| e.contains("capacity"))
}

#[tokio::test]
async fn live_cap_refuses_a_new_lobby_but_not_a_join_or_a_caster() {
    let base = serve(Some(1), None).await;
    let a = start(&base, json!({"callsign": "A"})).await;
    assert!(!refused(&a), "{a}");
    let wid = a["world"]["id"].as_str().unwrap().to_string();
    let b = start(&base, json!({"callsign": "B"})).await;
    assert!(refused(&b), "a second world over ARENA_MAX_LIVE_WORLDS=1 must be refused: {b}");
    assert!(b["rid"].as_str().unwrap().ends_with("-x"), "a refused start holds no seat: {b}");
    let c = start(&base, json!({"callsign": "C", "world": wid})).await;
    assert!(!refused(&c) && c["state"]["status"] != "finished", "joining the open lobby is never refused: {c}");
    let caster = start(&base, json!({"role": "caster"})).await;
    assert_eq!(caster["world"]["id"], wid, "a caster still attaches: {caster}");
}

#[tokio::test]
async fn daily_cap_counts_opened_worlds() {
    let base = serve(None, Some(2)).await;
    for n in ["A", "B"] {
        let r = start(&base, json!({"callsign": n})).await;
        assert!(!refused(&r), "{n}: {r}");
    }
    let r = start(&base, json!({"callsign": "C"})).await;
    assert!(refused(&r), "the third world in 24 h over ARENA_MAX_NEW_WORLDS_PER_DAY=2: {r}");
}

#[tokio::test]
async fn no_cap_by_default() {
    let base = serve(None, None).await;
    for n in ["A", "B", "C", "D"] {
        let r = start(&base, json!({"callsign": n})).await;
        assert!(!refused(&r), "{n}: {r}");
    }
}
