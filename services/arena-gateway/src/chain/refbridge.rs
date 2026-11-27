//! Reference bridge: `schema/bridge-api.md` served over [`MockChain`]. It is the executable form of the contract the
//! W4 bridge implements (the same contract suite runs against both), and it lets the gateway's [`HttpBridge`] be
//! tested end to end. Fault injection: lose the response of a job after applying it (the client must retry with the
//! same `Idempotency-Key` and get the first result), fail the next N requests with 503.
//!
//! [`HttpBridge`]: super::bridge::HttpBridge

use super::mock::MockChain;
use super::wire::{self, WireMatch, WireWorld};
use super::*;
use crate::auth::{bearer, bs58, Secret};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct BridgeFaults {
    /// Idempotency keys whose first response is lost after the job was applied (→ 503).
    pub lose_response: HashSet<String>,
    /// The next N requests fail with 503 before doing anything.
    pub fail_next: u32,
}

pub struct RefBridge {
    pub chain: Arc<MockChain>,
    token: Secret,
    /// Applied jobs: key → (request body, status, response).
    done: Mutex<HashMap<String, (Value, u16, Value)>>,
    /// One lock per Idempotency-Key: a retry that arrives while the first request is still running waits for it and
    /// gets its result (v1.2 §3 rule 7, "in-flight join"; matters for `create`, which can take a minute).
    inflight: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    matches: Mutex<HashMap<String, MatchKeys>>,
    pub faults: Mutex<BridgeFaults>,
    /// Applied job counts by kind (tests: a retried job is applied once).
    pub applied: Mutex<HashMap<String, u32>>,
}

type R = Arc<RefBridge>;

impl RefBridge {
    pub fn new(chain: Arc<MockChain>, token: Secret) -> R {
        Arc::new(RefBridge { chain, token, done: Default::default(), inflight: Default::default(), matches: Default::default(), faults: Default::default(), applied: Default::default() })
    }

    /// Pushes every chain event to the gateway (`POST {gateway}/internal/v1/chain-events`), as W4 must.
    pub fn push_events_to(self: &R, gateway: String, token: Secret) {
        let mut rx = self.chain.subscribe();
        tokio::spawn(async move {
            let c = reqwest::Client::new();
            loop {
                let e = match rx.recv().await {
                    Ok(e) => e,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                };
                for _ in 0..5 {
                    let r = c.post(format!("{gateway}/internal/v1/chain-events")).header("Authorization", token.bearer_value()).json(&wire::event_json(&e)).send().await;
                    if r.is_ok_and(|r| r.status().is_success()) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        });
    }
}

pub fn router(b: R) -> Router {
    Router::new()
        .route("/v1/matches", post(create))
        .route("/v1/matches/{m}/commit", post(commit))
        .route("/v1/matches/{m}/reveal", post(reveal))
        .route("/v1/matches/{m}/advance", post(advance))
        .route("/v1/matches/{m}/abort", post(abort))
        .route("/v1/matches/{m}/deadline", get(deadline))
        .route("/v1/matches/{m}/gate", get(gate))
        .route("/v1/matches/{m}/world", get(world))
        .with_state(b)
}

fn status_of(e: &ChainError) -> StatusCode {
    match e {
        ChainError::UnknownMatch => StatusCode::NOT_FOUND,
        ChainError::Transport(_) => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::CONFLICT,
    }
}

/// Auth, injected failures, then the idempotency cache around `f`.
async fn job<F, Fut>(b: &R, h: &HeaderMap, kind: &str, f: F) -> Response
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Value, ChainError>>,
{
    job_body(b, h, kind, Value::Null, f).await
}

/// [`job`] with the request body: a key seen with **another** body is not answered from the cache but evaluated
/// again (for a commit the chain then says `CommitMismatch`: the seat's ring holds another commitment).
async fn job_body<F, Fut>(b: &R, h: &HeaderMap, kind: &str, body: Value, f: F) -> Response
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Value, ChainError>>,
{
    if !bearer(h).is_some_and(|t| b.token.matches(t)) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": {"name": "Unauthorized"}}))).into_response();
    }
    {
        let mut f = b.faults.lock().unwrap();
        if f.fail_next > 0 {
            f.fail_next -= 1;
            return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": {"name": "Transport", "message": "injected"}}))).into_response();
        }
    }
    let key = h.get("Idempotency-Key").and_then(|v| v.to_str().ok()).map(String::from);
    let lock = key.as_ref().map(|k| b.inflight.lock().unwrap().entry(k.clone()).or_default().clone());
    let _held = match &lock {
        Some(l) => Some(l.lock().await),
        None => None,
    };
    if let Some(k) = &key {
        if let Some((rb, st, v)) = b.done.lock().unwrap().get(k).cloned() {
            if rb == body {
                return (StatusCode::from_u16(st).unwrap(), Json(v)).into_response();
            }
        }
    }
    let (st, v) = match f().await {
        Ok(v) => {
            *b.applied.lock().unwrap().entry(kind.to_string()).or_insert(0) += 1;
            (StatusCode::OK, v)
        }
        Err(e) => (status_of(&e), wire::error_json(&e)),
    };
    if let Some(k) = &key {
        // only applied jobs are stored: a refusal depends on the state at the time (RevealNotOpen before the last
        // commit, DecisionOpen before the deadline…) and must be re-evaluated when the job is sent again
        if st == StatusCode::OK {
            b.done.lock().unwrap().insert(k.clone(), (body.clone(), st.as_u16(), v.clone()));
        }
        if b.faults.lock().unwrap().lose_response.remove(k) {
            return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": {"name": "Transport", "message": "injected: response lost"}}))).into_response();
        }
    }
    (st, Json(v)).into_response()
}

/// The mock `WorldAcc` address of a match (base58).
pub fn world_account(m: &MatchKeys) -> String {
    use sha2::{Digest, Sha256};
    let h: [u8; 32] = Sha256::digest([b"mock-world".as_slice(), &m.arena].concat()).into();
    bs58(&h)
}

/// A mock rollup JSON-RPC over the same mock chain: `getMultipleAccounts` (the `Arena` and `WorldAcc` accounts in
/// the v1.2 layout, `chain::rpc::encode`) and `getSlot`. Counts requests per method (tests: polling, no subscription).
pub fn rpc_router(b: R) -> Router {
    Router::new().route("/", post(rpc)).with_state(b)
}

async fn rpc(State(b): State<R>, Json(v): Json<Value>) -> Response {
    let method = v["method"].as_str().unwrap_or("").to_string();
    *b.applied.lock().unwrap().entry(format!("rpc:{method}")).or_insert(0) += 1;
    let result = match method.as_str() {
        "getSlot" => json!(b.chain.now_slot()),
        "getMultipleAccounts" => {
            let addrs: Vec<String> = v["params"][0].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let ms: Vec<MatchKeys> = b.matches.lock().unwrap().values().copied().collect();
            let mut out = Vec::new();
            for a in &addrs {
                let hit = ms.iter().find(|m| &bs58(&m.arena) == a || &world_account(m) == a);
                let data = match hit {
                    Some(m) => match b.chain.read_world(m).await {
                        Ok(w) => {
                            let expired = b.chain.faults.lock().unwrap().expired.contains(&w.beat);
                            let (ar, wo) = crate::chain::rpc::encode(&w, if expired { 0 } else { w.deadline_slot });
                            Some(if &bs58(&m.arena) == a { ar } else { wo })
                        }
                        Err(_) => None,
                    },
                    None => None,
                };
                out.push(data.map(|d| json!({"data": [base64::Engine::encode(&base64::engine::general_purpose::STANDARD, d), "base64"], "owner": "mock", "lamports": 1})).unwrap_or(Value::Null));
            }
            json!({"context": {"slot": b.chain.now_slot()}, "value": out})
        }
        _ => return Json(json!({"jsonrpc": "2.0", "id": v["id"], "error": {"code": -32601, "message": "method not found"}})).into_response(),
    };
    Json(json!({"jsonrpc": "2.0", "id": v["id"], "result": result})).into_response()
}

fn keys(b: &R, m: &str) -> Result<MatchKeys, ChainError> {
    b.matches.lock().unwrap().get(m).copied().ok_or(ChainError::UnknownMatch)
}

async fn create(State(b): State<R>, h: HeaderMap, Json(v): Json<Value>) -> Response {
    let b2 = b.clone();
    job(&b, &h, "create", || async move {
        let spec = MatchSpec {
            agent_mask: v["agent_mask"].as_u64().ok_or(ChainError::GateBadArg)? as u16,
            window_ms: v["window_ms"].as_u64().unwrap_or(10_000) as u32,
            seed: v["seed"].as_str().and_then(wire::hex32),
            final_alive: v["final_alive"].as_u64().map(|x| x as u16),
            seats: v["seats"]
                .as_array()
                .map(|a| a.iter().map(|x| SeatSpec { slot: x["slot"].as_u64().unwrap_or(255) as u8, claim_key: x["claim_key"].as_str().and_then(wire::key32), callsign: x["callsign"].as_str().map(String::from) }).collect())
                .unwrap_or_default(),
        };
        // §2.0: final_alive must name exactly 3 slots below 12 — refused before any transaction
        if spec.final_alive.is_some_and(|f| f.count_ones() != 3 || f >> MAX_PLAYERS != 0 || f & !spec.agent_mask != 0) {
            return Err(ChainError::GateBadArg);
        }
        let mut rx = b2.chain.subscribe();
        let m = b2.chain.create_match(&spec).await?;
        let mut seed = None;
        while let Ok(Ok(e)) = tokio::time::timeout(Duration::from_secs(1), rx.recv()).await {
            if let ChainEvent::GatedStart { m: k, seed: s, .. } = e {
                if k == m {
                    seed = Some(s);
                    break;
                }
            }
        }
        b2.matches.lock().unwrap().insert(bs58(&m.match_), m);
        let mut r = serde_json::to_value(WireMatch::of(&m)).unwrap();
        r["core_version"] = CORE_VERSION.into();
        r["world_account"] = world_account(&m).into();
        r["seed"] = seed.map(hex::encode).into();
        Ok(r)
    })
    .await
}

async fn commit(State(b): State<R>, h: HeaderMap, Path(mp): Path<String>, Json(v): Json<Value>) -> Response {
    let b2 = b.clone();
    job_body(&b, &h, "commit", v.clone(), || async move {
        let m = keys(&b2, &mp)?;
        let c = v["commit"].as_str().and_then(wire::hex32).ok_or(ChainError::GateBadArg)?;
        let tx = b2.chain.commit(&m, v["beat"].as_u64().unwrap_or(u64::MAX) as u32, v["slot"].as_u64().unwrap_or(255) as u8, c).await?;
        Ok(json!({"tx": tx.0}))
    })
    .await
}

async fn abort(State(b): State<R>, h: HeaderMap, Path(mp): Path<String>, Json(v): Json<Value>) -> Response {
    let b2 = b.clone();
    job(&b, &h, "abort", || async move {
        let m = keys(&b2, &mp)?;
        let tx = b2.chain.abort(&m, v["reason"].as_str().unwrap_or("")).await?;
        Ok(json!({"tx": tx.0}))
    })
    .await
}

async fn reveal(State(b): State<R>, h: HeaderMap, Path(mp): Path<String>, Json(v): Json<Value>) -> Response {
    let b2 = b.clone();
    job(&b, &h, "reveal", || async move {
        let m = keys(&b2, &mp)?;
        let salt: [u8; 16] = v["salt"].as_str().and_then(|s| hex::decode(s).ok()).and_then(|x| x.try_into().ok()).ok_or(ChainError::GateBadArg)?;
        let tx = b2.chain.reveal(&m, v["beat"].as_u64().unwrap_or(u64::MAX) as u32, v["slot"].as_u64().unwrap_or(255) as u8, v["code"].as_u64().unwrap_or(0) as u8, v["arg"].as_i64().unwrap_or(-1) as i8, salt).await?;
        Ok(json!({"tx": tx.0}))
    })
    .await
}

async fn advance(State(b): State<R>, h: HeaderMap, Path(mp): Path<String>, Json(v): Json<Value>) -> Response {
    let b2 = b.clone();
    job(&b, &h, "advance", || async move {
        let m = keys(&b2, &mp)?;
        let tx = b2.chain.advance(&m, v["beat"].as_u64().unwrap_or(u64::MAX) as u32).await?;
        Ok(json!({"tx": tx.0}))
    })
    .await
}

#[derive(Deserialize)]
struct PollQ {
    beat: u32,
    #[serde(default)]
    wait_ms: u64,
}

async fn deadline(State(b): State<R>, h: HeaderMap, Path(mp): Path<String>, Query(q): Query<PollQ>) -> Response {
    let b2 = b.clone();
    job(&b, &h, "deadline", || async move {
        let m = keys(&b2, &mp)?;
        b2.chain.await_deadline(&m, q.beat).await?;
        Ok(json!({"ready": true}))
    })
    .await
}

async fn gate(State(b): State<R>, h: HeaderMap, Path(mp): Path<String>, Query(q): Query<PollQ>) -> Response {
    let b2 = b.clone();
    job(&b, &h, "gate", || async move {
        let m = keys(&b2, &mp)?;
        let until = tokio::time::Instant::now() + Duration::from_millis(q.wait_ms.min(30_000));
        loop {
            match b2.chain.await_gate(&m, q.beat).await {
                Ok(w) => return Ok(json!({"ready": true, "world": WireWorld::of(&w)})),
                Err(ChainError::GateNotReached) if tokio::time::Instant::now() < until => tokio::time::sleep(Duration::from_millis(20)).await,
                Err(ChainError::GateNotReached) => return Ok(json!({"ready": false})),
                Err(e) => return Err(e),
            }
        }
    })
    .await
}

async fn world(State(b): State<R>, h: HeaderMap, Path(mp): Path<String>) -> Response {
    let b2 = b.clone();
    job(&b, &h, "world", || async move {
        let m = keys(&b2, &mp)?;
        let mut w = WireWorld::of(&b2.chain.read_world(&m).await?);
        w.world_account = Some(world_account(&m));
        Ok(serde_json::to_value(w).unwrap())
    })
    .await
}
