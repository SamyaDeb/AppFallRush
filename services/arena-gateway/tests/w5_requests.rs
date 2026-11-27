//! W5 requests (docs/arena/decisions/W5-DECISIONS.md, branch w5/gateway-requests): R-2 SSE ids + resume + a
//! `phase: round` event; R-3 the house caster yields to a Byte caster; R-4 HOUSE label on house-caster frames; R-5 a
//! narration `line` on caster acts, published in the `caster` frame.
use arena_gateway::arena::Pacing;
use arena_gateway::auth::Secret;
use arena_gateway::chain::mock::MockChain;
use arena_gateway::commit::SaltKey;
use arena_gateway::config::Config;
use arena_gateway::http::{router, App};
use arena_gateway::sim::MapSet;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &str = "test-service-token-0123456789";

async fn serve(deadline_ms: u64) -> String {
    let maps = Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap());
    let app = Arc::new(App {
        cfg: Config::default(),
        maps: maps.clone(),
        chain: Arc::new(MockChain::new(maps)),
        salt: Arc::new(SaltKey::for_tests(9)),
        service: Secret::new(TOKEN.as_bytes()),
        worlds: Default::default(),
        pacing: Pacing::new(Duration::from_millis(deadline_ms), false),
        store: None,
        token: Secret::new(b"test-token-secret-0123456789"),
        byte: Default::default(),
        chain_events: None,
    });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, router(app)).await.unwrap() });
    format!("127.0.0.1:{}", addr.port())
}

async fn world(base: &str, rounds: &str) -> String {
    let c = reqwest::Client::new();
    let w: Value = c.post(format!("http://{base}/internal/v1/worlds")).bearer_auth(TOKEN).json(&json!({"rounds": rounds, "seed": hex::encode([5u8; 32])})).send().await.unwrap().json().await.unwrap();
    w["id"].as_str().unwrap().to_string()
}

/// Reads SSE events `(id, event, data)` until `n` arrived or `secs` passed.
async fn sse(base: &str, world: &str, last_id: Option<u64>, n: usize, secs: u64) -> Vec<(u64, String, Value)> {
    let c = reqwest::Client::new();
    let mut rq = c.get(format!("http://{base}/internal/v1/worlds/{world}/events")).bearer_auth(TOKEN);
    if let Some(i) = last_id {
        rq = rq.header("last-event-id", i.to_string());
    }
    let mut r = rq.send().await.unwrap();
    let mut buf = String::new();
    let mut out = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(secs);
    while out.len() < n {
        let Ok(Ok(Some(chunk))) = tokio::time::timeout_at(until, r.chunk()).await else { break };
        buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(i) = buf.find("\n\n") {
            let block: String = buf[..i].to_string();
            buf = buf[i + 2..].to_string();
            let (mut id, mut ev, mut data) = (0u64, String::new(), String::new());
            for line in block.lines() {
                if let Some(x) = line.strip_prefix("id:") {
                    id = x.trim().parse().unwrap_or(0);
                } else if let Some(x) = line.strip_prefix("event:") {
                    ev = x.trim().to_string();
                } else if let Some(x) = line.strip_prefix("data:") {
                    data.push_str(x.trim_start());
                }
            }
            if !data.is_empty() {
                out.push((id, ev, serde_json::from_str(&data).unwrap_or(Value::Null)));
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r2_sse_events_carry_ids_and_resume_from_last_event_id() {
    let base = serve(200).await;
    let id = world(&base, "full").await;
    let first = sse(&base, &id, None, 6, 30).await;
    assert!(first.len() >= 6, "events: {first:?}");
    let ids: Vec<u64> = first.iter().map(|x| x.0).collect();
    assert!(ids.windows(2).all(|w| w[1] == w[0] + 1), "ids increase by 1: {ids:?}");
    // a round event is among the first events (round 1 opens)
    let round = sse(&base, &id, Some(0), 400, 3).await;
    assert!(round.iter().any(|x| x.1 == "phase" && x.2["phase"] == "round" && x.2["round"] == 1), "phase round event");
    // resume: reconnect naming the 3rd id, the next event is the 4th (from the ring), no gap, no duplicate
    let resumed = sse(&base, &id, Some(ids[2]), 3, 30).await;
    assert_eq!(resumed.first().map(|x| x.0), Some(ids[3]), "resume continues after Last-Event-ID");
    assert!(resumed.windows(2).all(|w| w[1].0 == w[0].0 + 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn r3_r4_r5_house_caster_labelled_with_lines_and_yields_to_byte() {
    let base = serve(300).await;
    let id = world(&base, "final_only").await;
    let c = reqwest::Client::new();
    // auth
    let r = c.post(format!("http://{base}/internal/v1/worlds/{id}/caster/act")).json(&json!({"action": "pass"})).send().await.unwrap();
    assert_eq!(r.status(), 401);
    // spectator socket: collect caster frames
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{base}/v1/watch/{id}")).await.unwrap();
    // house caster: pass with a line (control characters dropped, ≤ 140 chars)
    let line = format!("Nell clings to the upper shelf!\u{7}{}", "x".repeat(200));
    let v: Value = c.post(format!("http://{base}/internal/v1/worlds/{id}/caster/act")).bearer_auth(TOKEN).json(&json!({"action": "pass", "line": line})).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["label"], "HOUSE CASTER");
    assert!(v["error"].is_null(), "{v}");
    let v: Value = c.post(format!("http://{base}/internal/v1/worlds/{id}/caster/act")).bearer_auth(TOKEN).json(&json!({"action": "focus", "arg": "house-bolt"})).send().await.unwrap().json().await.unwrap();
    assert!(v["error"].is_null(), "{v}");
    let mut seen_line = None;
    let mut seen_focus = None;
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while seen_line.is_none() || seen_focus.is_none() {
        let Ok(Some(Ok(m))) = tokio::time::timeout_at(until, ws.next()).await else { break };
        if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
            let f: Value = serde_json::from_str(&t).unwrap();
            if f["t"] == "caster" && f["action"] == "line" {
                seen_line = Some(f.clone());
            }
            if f["t"] == "caster" && f["action"] == "focus" {
                seen_focus = Some(f.clone());
            }
        }
    }
    let l = seen_line.expect("a caster line frame");
    assert_eq!(l["by"], "HOUSE");
    assert_eq!(l["of"], "pass");
    let text = l["line"].as_str().unwrap();
    assert!(text.starts_with("Nell clings to the upper shelf!") && text.chars().count() <= 140 && !text.contains('\u{7}'));
    assert_eq!(seen_focus.expect("a focus frame")["by"], "HOUSE");
    // a Byte caster attaches: the house caster yields (refused, nothing published) while it is active
    let st: Value = c.post(format!("http://{base}/v1/start")).json(&json!({"world": id, "callsign": "Byte", "role": "caster"})).send().await.unwrap().json().await.unwrap();
    assert!(st["apiKey"].is_string());
    let v: Value = c.post(format!("http://{base}/internal/v1/worlds/{id}/caster/act")).bearer_auth(TOKEN).json(&json!({"action": "pass", "line": "should not appear"})).send().await.unwrap().json().await.unwrap();
    assert!(v["error"].as_str().unwrap_or("").contains("yields"), "{v}");
    assert_eq!(v["byte_caster_active"], true);
    // the Byte caster's own line is published labelled BYTE
    let key = st["apiKey"].as_str().unwrap();
    let v: Value = c.post(format!("http://{base}/v1/act")).bearer_auth(key).json(&json!({"action": "pass", "line": "Byte here, what a Final!"})).send().await.unwrap().json().await.unwrap();
    assert!(v["error"].is_null(), "{v}");
    let mut byte_line = None;
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while byte_line.is_none() {
        let Ok(Some(Ok(m))) = tokio::time::timeout_at(until, ws.next()).await else { break };
        if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
            let f: Value = serde_json::from_str(&t).unwrap();
            assert_ne!(f["line"], "should not appear", "a yielded house line was published");
            if f["t"] == "caster" && f["action"] == "line" && f["by"] == "BYTE" {
                byte_line = Some(f);
            }
        }
    }
    assert_eq!(byte_line.expect("Byte line frame")["line"], "Byte here, what a Final!");
}
