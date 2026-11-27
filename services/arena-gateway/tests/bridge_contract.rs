//! W2d / v1.2: the gateway ↔ bridge contract (`schema/bridge-api.md` **v1.2**). By default it runs against the reference bridge
//! (`chain::refbridge`, the contract over the mock chain). **W4:** point it at your bridge with
//! `ARENA_BRIDGE_CONTRACT_URL=http://127.0.0.1:<port> ARENA_BRIDGE_CONTRACT_TOKEN=<token>`; then the tests that need
//! fault injection or the gateway push loop are skipped, and the rest must pass unchanged.
use arena_gateway::arena::Pacing;
use arena_gateway::auth::Secret;
use arena_gateway::beat::{run_beat, Verify};
use arena_gateway::chain::bridge::{HttpBridge, Retry};
use arena_gateway::chain::mock::MockChain;
use arena_gateway::chain::refbridge::{self, RefBridge};
use arena_gateway::chain::{ChainBridge, ChainError, MatchSpec};
use arena_gateway::commit::{commitment, SaltKey};
use arena_gateway::config::Config;
use arena_gateway::http::{router, App};
use arena_gateway::sim::{MapSet, MatchSetup, Sim};
use rush_core::bots::intent::Intent;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &[u8] = b"bridge-contract-token-0123456789";

fn maps() -> Arc<MapSet> {
    Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap())
}
/// The token of the bridge under test (env for an external bridge, else the reference bridge's).
fn token_bytes() -> Vec<u8> {
    std::env::var("ARENA_BRIDGE_CONTRACT_TOKEN").ok().filter(|_| external().is_some()).map(|t| t.into_bytes()).unwrap_or_else(|| TOKEN.to_vec())
}
fn external() -> Option<(String, Secret)> {
    let u = std::env::var("ARENA_BRIDGE_CONTRACT_URL").ok()?;
    let t = std::env::var("ARENA_BRIDGE_CONTRACT_TOKEN").ok()?;
    Some((u, Secret::new(t.as_bytes())))
}

async fn ref_bridge() -> (String, Arc<RefBridge>) {
    let rb = RefBridge::new(Arc::new(MockChain::new(maps())), Secret::new(TOKEN));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let r = refbridge::router(rb.clone());
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    (format!("http://127.0.0.1:{port}"), rb)
}

fn client(url: &str, tok: Secret) -> HttpBridge {
    let mut b = HttpBridge::new(url, tok);
    b.retry = Retry { attempts: 6, base: Duration::from_millis(10), max: Duration::from_millis(100), timeout: Duration::from_secs(10), poll: Duration::from_millis(500), poll_total: Duration::from_secs(30) };
    b
}

/// The bridge under test: external (W4) or the reference bridge.
async fn target() -> (HttpBridge, Option<Arc<RefBridge>>) {
    if let Some((u, t)) = external() {
        return (client(&u, t), None);
    }
    let (u, rb) = ref_bridge().await;
    (client(&u, Secret::new(TOKEN)), Some(rb))
}

fn seed(n: u8) -> [u8; 32] {
    [n; 32]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn contract_program_rules_and_error_mapping() {
    let (b, _) = target().await;
    let key = SaltKey::for_tests(21);
    let (m, vrf) = created(&b, &MatchSpec { agent_mask: 0xFFF, window_ms: 10_000, seed: external().is_none().then(|| seed(4)), final_alive: None, ..Default::default() }).await;
    let auto = Intent::AUTO;
    let c = |s: u8, beat: u32| commitment(&m, s, beat, auto.to_bytes(), &key.salt(&m, s, beat));
    let w0 = b.read_world(&m).await.unwrap();
    assert_eq!((w0.core_version, w0.beat, w0.gate_reached, w0.elig_mask), (3, 0, true, 0xFFF), "beat 0 open at the start");
    assert!(rush_core::world::World::from_bytes(&w0.bytes).is_some(), "World bytes decode");
    assert_eq!(b.commit(&m, 1, 0, c(0, 1)).await, Err(ChainError::WrongBeat { expected: 0 }));
    assert_eq!(b.commit(&m, 0, 12, c(0, 0)).await, Err(ChainError::SlotOut));
    b.commit(&m, 0, 0, c(0, 0)).await.unwrap();
    assert_eq!(b.reveal(&m, 0, 0, auto.code, auto.arg, key.salt(&m, 0, 0)).await, Err(ChainError::RevealNotOpen));
    for s in 1..12 {
        b.commit(&m, 0, s, c(s, 0)).await.unwrap();
    }
    assert_eq!(b.reveal(&m, 0, 0, auto.code, auto.arg, key.salt(&m, 0, 9)).await, Err(ChainError::BadRevealHash));
    b.reveal(&m, 0, 0, auto.code, auto.arg, key.salt(&m, 0, 0)).await.unwrap();
    let adv = b.advance(&m, 0).await.unwrap();
    // the same job again (same Idempotency-Key) is the same result, not a second advance
    assert_eq!(b.advance(&m, 0).await, Ok(adv));
    // a refusal is not stored: a commit for the wrong beat is refused again, with the current beat
    for _ in 0..2 {
        assert_eq!(b.commit(&m, 5, 0, c(0, 5)).await, Err(ChainError::WrongBeat { expected: 1 }));
    }
    let g = b.await_gate(&m, 0).await.unwrap();
    assert_eq!((g.beat, g.gate_reached), (1, true));
    // a fresh preview of beat 0 (from the seed the bridge reported) equals the chain's gate, byte for byte
    let mut sim = Sim::new_match(maps(), MatchSetup::full(vrf, 0xFFF));
    assert_eq!(w0.bytes, sim.to_bytes(), "the start World = Sim::new_match(reported seed)");
    sim.set_records(g.cur_intents);
    sim.run_beat(|_, _| {});
    assert_eq!(g.bytes, sim.to_bytes(), "the gate of beat 0 = the preview");
    let bad = arena_gateway::commit::MatchKeys { arena: [9; 32], match_: [9; 32] };
    assert_eq!(b.read_world(&bad).await.err(), Some(ChainError::UnknownMatch));
    cleanup(&b, &m).await;
}

/// Frees the bridge's arena (a pooled bridge has few, CP-05): `abort` the match, best effort.
async fn cleanup(b: &HttpBridge, m: &arena_gateway::commit::MatchKeys) {
    if let Err(e) = b.abort(m, "contract suite cleanup").await {
        eprintln!("cleanup: abort refused ({e}); a pooled bridge may run out of arenas");
    }
}

/// A fault-injecting HTTP proxy between the gateway's client and **any** bridge (the reference one or an external
/// one): it can lose the response of a job after the bridge applied it (→ 503 to the client) and fail the next N
/// requests with 503 before forwarding. So the lost-response tests run against an external bridge too.
#[derive(Default)]
struct ProxyFaults {
    lose_response: std::collections::HashSet<String>,
    fail_next: u32,
}
struct Proxy {
    upstream: String,
    c: reqwest::Client,
    faults: std::sync::Mutex<ProxyFaults>,
    /// Responses lost so far (the bridge applied the job, the client saw 503).
    lost: std::sync::Mutex<Vec<String>>,
}

async fn proxy_handler(axum::extract::State(p): axum::extract::State<Arc<Proxy>>, req: axum::extract::Request) -> axum::response::Response {
    use axum::response::IntoResponse;
    {
        let mut f = p.faults.lock().unwrap();
        if f.fail_next > 0 {
            f.fail_next -= 1;
            return (axum::http::StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({"error": {"name": "Transport", "message": "proxy: injected"}}))).into_response();
        }
    }
    let (parts, body) = req.into_parts();
    let body = axum::body::to_bytes(body, usize::MAX).await.unwrap_or_default();
    let url = format!("{}{}", p.upstream, parts.uri.path_and_query().map(|x| x.as_str()).unwrap_or("/"));
    let mut rq = p.c.request(parts.method.clone(), &url).body(body.to_vec());
    for h in ["authorization", "idempotency-key", "content-type"] {
        if let Some(v) = parts.headers.get(h) {
            rq = rq.header(h, v.as_bytes());
        }
    }
    let key = parts.headers.get("idempotency-key").and_then(|v| v.to_str().ok()).map(String::from);
    let r = match rq.send().await {
        Ok(r) => r,
        Err(_) => return (axum::http::StatusCode::BAD_GATEWAY, "proxy: upstream unreachable").into_response(),
    };
    let st = axum::http::StatusCode::from_u16(r.status().as_u16()).unwrap();
    let bytes = r.bytes().await.unwrap_or_default();
    if let Some(k) = key {
        if p.faults.lock().unwrap().lose_response.remove(&k) {
            p.lost.lock().unwrap().push(k);
            return (axum::http::StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({"error": {"name": "Transport", "message": "proxy: response lost"}}))).into_response();
        }
    }
    (st, [("content-type", "application/json")], bytes).into_response()
}

/// The bridge under test behind a fault proxy: (client via the proxy, the proxy, the reference bridge if local).
async fn target_via_proxy() -> (HttpBridge, Arc<Proxy>, Option<Arc<RefBridge>>, Secret) {
    let (upstream, tok, rb) = match external() {
        Some((u, t)) => (u.trim_end_matches('/').to_string(), t, None),
        None => {
            let (u, rb) = ref_bridge().await;
            (u, Secret::new(TOKEN), Some(rb))
        }
    };
    let p = Arc::new(Proxy { upstream, c: reqwest::Client::new(), faults: Default::default(), lost: Default::default() });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let r = axum::Router::new().fallback(proxy_handler).with_state(p.clone());
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    let c = client(&format!("http://127.0.0.1:{port}"), Secret::new(&token_bytes()));
    (c, p, rb, tok)
}

/// The VRF seed the bridge reported for `m` (the create response → `GatedStart`, emitted by `HttpBridge`).
async fn created(b: &HttpBridge, spec: &MatchSpec) -> (arena_gateway::commit::MatchKeys, [u8; 32]) {
    let mut rx = b.subscribe();
    let m = b.create_match(spec).await.unwrap();
    loop {
        match rx.try_recv() {
            Ok(arena_gateway::chain::ChainEvent::GatedStart { m: k, seed, core_version, .. }) if k == m => {
                assert_eq!(core_version, 3);
                return (m, seed);
            }
            Ok(_) => continue,
            Err(_) => panic!("the create response carried no seed / core_version"),
        }
    }
}

/// A job whose response is lost after it was applied is retried with the same Idempotency-Key and returns the first
/// result; it is applied once (else the retried advance would fail WrongBeat and the retry would not return 200).
/// Runs against an external bridge through the fault proxy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retries_after_a_lost_response_are_idempotent() {
    let (b, proxy, rb, _) = target_via_proxy().await;
    let key = SaltKey::for_tests(22);
    let (m, _) = created(&b, &MatchSpec { agent_mask: 0b11, window_ms: 10_000, seed: external().is_none().then(|| seed(5)), final_alive: None, ..Default::default() }).await;
    let p = arena_gateway::auth::bs58(&m.match_);
    {
        let mut f = proxy.faults.lock().unwrap();
        f.lose_response.insert(format!("commit:{p}:0:0"));
        f.lose_response.insert(format!("reveal:{p}:0:1"));
        f.lose_response.insert(format!("advance:{p}:0"));
    }
    let auto = Intent::AUTO;
    let c0 = commitment(&m, 0, 0, auto.to_bytes(), &key.salt(&m, 0, 0));
    let tx0 = b.commit(&m, 0, 0, c0).await.unwrap();
    assert!(!tx0.0.is_empty());
    b.commit(&m, 0, 1, commitment(&m, 1, 0, auto.to_bytes(), &key.salt(&m, 1, 0))).await.unwrap();
    for s in 0..2 {
        b.reveal(&m, 0, s, auto.code, auto.arg, key.salt(&m, s, 0)).await.unwrap();
    }
    b.advance(&m, 0).await.unwrap();
    assert_eq!(proxy.lost.lock().unwrap().len(), 3, "the three responses were lost after the bridge applied the jobs");
    let w = b.read_world(&m).await.unwrap();
    assert_eq!(w.beat, 1, "one advance");
    assert_eq!(w.cur_intents[0], auto.to_bytes());
    if let Some(rb) = rb {
        let a = rb.applied.lock().unwrap().clone();
        assert_eq!((a["commit"], a["reveal"], a["advance"]), (2, 2, 1), "each job applied once");
    }
    // a second explicit call with the same job returns the cached result, not a second application
    assert_eq!(b.commit(&m, 0, 0, c0).await.unwrap(), tx0, "same key, same commitment → the first response");
    assert!(b.advance(&m, 0).await.is_ok(), "same advance job → the first response, not WrongBeat");
    // transient 503s are retried
    proxy.faults.lock().unwrap().fail_next = 3;
    assert_eq!(b.read_world(&m).await.unwrap().beat, 1);
    cleanup(&b, &m).await;
}

/// A whole match through the gateway over HTTP: gateway (HttpBridge) → bridge → chain, chain events pushed back to
/// `/internal/v1/chain-events`; every beat verified; the "✓ on Solana" ticker gets commit / reveal / advance
/// confirmations and the settle; runs finish on the settle. **External bridge:** set
/// `ARENA_BRIDGE_CONTRACT_GATEWAY=127.0.0.1:<port>` and start the bridge with `ARENA_GATEWAY_URL=http://<that>` (and the
/// same token): the test's gateway listens there. Without it the test returns early against an external bridge.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_match_through_the_http_bridge_with_pushed_events() {
    let gw_addr = std::env::var("ARENA_BRIDGE_CONTRACT_GATEWAY").ok();
    if external().is_some() && gw_addr.is_none() {
        eprintln!("full_match_through_the_http_bridge_with_pushed_events: skipped (set ARENA_BRIDGE_CONTRACT_GATEWAY and the bridge's ARENA_GATEWAY_URL)");
        return;
    }
    let (burl, tok, rb) = match external() {
        Some((u, t)) => (u, t, None),
        None => {
            let (u, rb) = ref_bridge().await;
            (u, Secret::new(TOKEN), Some(rb))
        }
    };
    let maps = maps();
    let hb = client(&burl, Secret::new(&token_bytes()));
    let sender = hb.sender();
    let mut app = App::new(Config::default(), maps.clone(), Arc::new(hb), SaltKey::for_tests(23), Secret::new(b"contract-service-token-00000"), Secret::new(b"contract-token-secret-000000"), Pacing::new(Duration::from_millis(30), false), None);
    app.chain_events = Some((sender, Secret::new(&token_bytes())));
    let app = Arc::new(app);
    let l = tokio::net::TcpListener::bind(gw_addr.as_deref().unwrap_or("127.0.0.1:0")).await.unwrap();
    let gw = format!("127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, router(app)).await.unwrap() });
    if let Some(rb) = &rb {
        rb.push_events_to(format!("http://{gw}"), Secret::new(TOKEN));
    }
    let c = reqwest::Client::new();
    // the events route: auth and schema
    assert_eq!(c.post(format!("http://{gw}/internal/v1/chain-events")).json(&json!({})).send().await.unwrap().status(), 401);
    let r = c.post(format!("http://{gw}/internal/v1/chain-events")).header("Authorization", tok.bearer_value()).json(&json!({"kind": "Nope"})).send().await.unwrap();
    assert_eq!(r.status(), 422);
    let w: Value = c.post(format!("http://{gw}/internal/v1/worlds")).bearer_auth("contract-service-token-00000").json(&json!({"rounds": "final_only", "seed": hex::encode(seed(6))})).send().await.unwrap().json().await.unwrap();
    let id = w["id"].as_str().unwrap_or_else(|| panic!("create failed: {w}")).to_string();
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{gw}/v1/watch/{id}?from_beat=0")).await.unwrap();
    use futures_util::StreamExt;
    let mut kinds = std::collections::BTreeMap::<String, u32>::new();
    let mut verified = 0;
    let mut adv_beats: Vec<u64> = Vec::new();
    while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_secs(120), ws.next()).await {
        if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["t"] == "chain" {
                *kinds.entry(v["kind"].as_str().unwrap().to_string()).or_default() += 1;
                if v["kind"] == "advance" {
                    adv_beats.push(v["beat"].as_u64().unwrap());
                }
                assert!(v["tx"].as_str().is_some_and(|t| !t.is_empty()));
            }
            if v["t"] == "verify" && v["ok"] == true {
                verified += 1;
            }
            assert_ne!(v["t"], "reload", "no P0 over the HTTP bridge: {v}");
            if v["t"] == "chain" && v["kind"] == "settle" {
                break;
            }
        }
    }
    println!("confirmations: {kinds:?}, verified beats: {verified}");
    for k in ["commit", "reveal", "advance", "settle"] {
        assert!(kinds.get(k).copied().unwrap_or(0) > 0, "no {k} confirmation");
    }
    // the settle confirmation can arrive before the driver logged the last beat
    let mut rp = Value::Null;
    for _ in 0..500 {
        rp = c.get(format!("http://{gw}/replay/{id}")).send().await.unwrap().json().await.unwrap();
        if rp["finished"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let beats = rp["beats"].as_array().unwrap();
    assert!(beats.iter().all(|b| b["verified"] == true));
    let mut d = adv_beats.clone();
    d.sort();
    d.dedup();
    assert_eq!(d.len(), beats.len(), "one advance confirmation per beat: {adv_beats:?}");
    let seat = w["seats"][0]["id"].as_str().unwrap();
    let mut st = Value::Null;
    for _ in 0..100 {
        st = c.get(format!("http://{gw}/internal/v1/worlds/{id}/seats/{seat}/state")).bearer_auth("contract-service-token-00000").send().await.unwrap().json().await.unwrap();
        if st["status"] == "finished" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(st["status"], "finished", "runs finish once the chain settled");
}

/// Beat-level: the gateway's beat driver over HttpBridge keeps preview = chain, including lost advance responses
/// (injected by the proxy, so it runs against an external bridge too; the preview uses the seed the bridge reported).
/// `ARENA_BRIDGE_CONTRACT_BEATS` (default 40) sets how many beats.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn beats_over_http_with_a_lost_advance_response_stay_verified() {
    let (b, proxy, _, _) = target_via_proxy().await;
    let key = SaltKey::for_tests(24);
    let (m, vrf) = created(&b, &MatchSpec { agent_mask: 0xFFF, window_ms: 10_000, seed: external().is_none().then(|| seed(7)), final_alive: None, ..Default::default() }).await;
    let mut sim = Sim::new_match(maps(), MatchSetup::full(vrf, 0xFFF));
    let p = arena_gateway::auth::bs58(&m.match_);
    for beat in [3, 10, 20] {
        proxy.faults.lock().unwrap().lose_response.insert(format!("advance:{p}:{beat}"));
    }
    let n: u32 = std::env::var("ARENA_BRIDGE_CONTRACT_BEATS").ok().and_then(|x| x.parse().ok()).unwrap_or(40);
    let mut elig = 0xFFF;
    for beat in 0..n {
        let r = run_beat(&b, &m, &key, &mut sim, 0xFFF, elig, beat, &[None; 12], |_, _| {}).await.unwrap();
        assert!(matches!(r.verify, Verify::Ok { .. }), "beat {beat}: {:?}", r.verify);
        elig = r.next_elig;
        if sim.done() {
            break;
        }
    }
    let lost = proxy.lost.lock().unwrap().len();
    assert_eq!(lost, [3, 10, 20].iter().filter(|&&b| b < n).count(), "the advance responses were lost and retried");
    if !sim.done() {
        cleanup(&b, &m).await;
    }
}

#[test]
fn rpc_layout_round_trip() {
    use arena_gateway::chain::rpc::{decode, encode, off};
    let w = arena_gateway::chain::ChainWorld {
        core_version: 3,
        beat: 17,
        gate_reached: true,
        gate_tick: 4_380,
        bytes: (0..2_037u32).map(|i| (i * 7) as u8).collect(),
        cur_intents: core::array::from_fn(|s| [s as u8, 0xFF - s as u8]),
        live_mask: 0x0F0F,
        auto_mask: 0x0003,
        elig_mask: 0x0FFF,
        drop_cut: 2,
        drops: vec![],
        deadline_slot: 99,
        slot: 0,
        slot_ms: 50,
        over: 1,
    };
    let (a, wo) = encode(&w, 99);
    assert_eq!((a.len(), off::BEAT, off::CUR_INTENTS, off::WORLD_BYTES, off::SLOT_MS, off::OVER), (1_624, 1_436, 1_468, 208, 1_426, 1_560), "program-gated.md v1.2 §2.1 offsets");
    let (d, dl) = decode(&a, &wo).unwrap();
    assert_eq!((d.beat, d.gate_reached, d.gate_tick, d.cur_intents, d.live_mask, d.auto_mask, d.elig_mask, d.drop_cut, d.core_version, dl), (17, true, 4_380, w.cur_intents, 0x0F0F, 3, 0x0FFF, 2, 3, 99));
    assert_eq!((d.deadline_slot, d.slot_ms, d.over), (99, 50, 1));
    assert_eq!(d.bytes, w.bytes);
}

async fn mock_rpc(rb: Arc<RefBridge>) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let r = refbridge::rpc_router(rb);
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    format!("http://127.0.0.1:{port}")
}

/// doc 17 §8: the World is read by polling every 150 ms, one request in flight — measured: while a gate is not
/// reached for ~1 s, the reader sends ≈ 1000 / 150 requests, not a stream.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_world_is_polled_every_150_ms() {
    let (burl, rb) = ref_bridge().await;
    let mut b = client(&burl, Secret::new(TOKEN));
    b.rpc = Some(arena_gateway::chain::rpc::RpcReader::new(&mock_rpc(rb.clone()).await));
    let b = Arc::new(b);
    let key = SaltKey::for_tests(25);
    let m = b.create_match(&MatchSpec { agent_mask: 0b11, window_ms: 10_000, seed: Some(seed(9)), final_alive: None, ..Default::default() }).await.unwrap();
    let auto = Intent::AUTO;
    for s in 0..2 {
        b.commit(&m, 0, s, commitment(&m, s, 0, auto.to_bytes(), &key.salt(&m, s, 0))).await.unwrap();
    }
    for s in 0..2 {
        b.reveal(&m, 0, s, auto.code, auto.arg, key.salt(&m, s, 0)).await.unwrap();
    }
    let before = rb.applied.lock().unwrap().get("rpc:getMultipleAccounts").copied().unwrap_or(0);
    let b2 = b.clone();
    let adv = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        b2.advance(&m, 0).await.unwrap();
    });
    let t0 = std::time::Instant::now();
    let g = b.await_gate(&m, 0).await.unwrap();
    let waited = t0.elapsed();
    adv.await.unwrap();
    let polls = rb.applied.lock().unwrap()["rpc:getMultipleAccounts"] - before;
    println!("gate after {waited:?}: {polls} polls");
    assert_eq!((g.beat, g.gate_reached), (1, true));
    assert!(waited >= Duration::from_millis(1_000) && waited < Duration::from_millis(1_400), "{waited:?}");
    assert!((6..=9).contains(&polls), "≈ 1 s / 150 ms polls, got {polls}");
    assert_eq!(rb.applied.lock().unwrap().get("gate"), None, "the bridge's gate long-poll was not used");
}

/// A whole match where every verification reads the World from the (mock) rollup RPC, not from the bridge.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_match_verified_from_the_rollup_rpc() {
    let (burl, rb) = ref_bridge().await;
    let mut b = client(&burl, Secret::new(TOKEN));
    b.rpc = Some(arena_gateway::chain::rpc::RpcReader::new(&mock_rpc(rb.clone()).await));
    let key = SaltKey::for_tests(26);
    let fin = 0b111u16;
    let m = b.create_match(&MatchSpec { agent_mask: fin, window_ms: 10_000, seed: Some(seed(10)), final_alive: Some(fin), ..Default::default() }).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup { seed: seed(10), agent_mask: fin, final_alive: Some(fin) });
    let (mut beat, mut elig) = (0u32, fin);
    while !sim.done() {
        let r = run_beat(&b, &m, &key, &mut sim, fin, elig, beat, &[None; 12], |_, _| {}).await.unwrap();
        assert!(matches!(r.verify, Verify::Ok { .. }), "beat {beat}: {:?}", r.verify);
        elig = r.next_elig;
        beat += 1;
    }
    let a = rb.applied.lock().unwrap().clone();
    println!("{beat} beats verified from the RPC; rpc reads {:?}", a.get("rpc:getMultipleAccounts"));
    assert!(a["rpc:getMultipleAccounts"] >= beat);
    assert_eq!(a.get("gate"), None);
}

/// doc 17 §8: the gateway never subscribes to accounts (the subscription delivered ~1.2 complete ticks/s on devnet).
#[test]
fn no_account_subscription_in_the_gateway() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let code: String = std::fs::read_to_string(&p).unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
                for bad in ["accountSubscribe", "onAccountChange", "programSubscribe"] {
                    assert!(!code.contains(bad), "{} uses {bad}", p.display());
                }
            }
        }
    }
}

/// bridge-api v1.2 §2.2 (CP-04): a beat's commits are sent all at once, then its reveals all at once (the bridge
/// coalesces them into transactions: ≤ 5 commits with its fee payer, ≤ 12 reveals); each seat job answers for its
/// own instruction. The same commitment again is the first result; another commitment for the seat is
/// `CommitMismatch` (409), never a 200.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn contract_v1_2_concurrent_seat_jobs_and_commit_mismatch() {
    use futures_util::future::join_all;
    let (b, _) = target().await;
    let key = SaltKey::for_tests(27);
    let m = b.create_match(&MatchSpec { agent_mask: 0xFFF, window_ms: 10_000, seed: external().is_none().then(|| seed(11)), final_alive: None, ..Default::default() }).await.unwrap();
    let auto = Intent::AUTO;
    let c = |s: u8| commitment(&m, s, 0, auto.to_bytes(), &key.salt(&m, s, 0));
    let commits = join_all((0..12u8).map(|s| b.commit(&m, 0, s, c(s)))).await;
    let txs: Vec<String> = commits.into_iter().map(|r| r.unwrap().0).collect();
    let distinct: std::collections::BTreeSet<&String> = txs.iter().collect();
    println!("12 concurrent commits landed in {} transaction(s)", distinct.len());
    assert_eq!(b.commit(&m, 0, 3, c(3)).await.unwrap().0, txs[3], "the same commitment again: the first result");
    match b.commit(&m, 0, 3, [0xAB; 32]).await {
        Err(ChainError::CommitMismatch { existing }) => assert!(existing.is_none_or(|e| e == c(3)), "existing = the ring's commitment"),
        r => panic!("another commitment for the seat must be CommitMismatch, got {r:?}"),
    }
    let reveals = join_all((0..12u8).map(|s| b.reveal(&m, 0, s, auto.code, auto.arg, key.salt(&m, s, 0)))).await;
    assert!(reveals.iter().all(|r| r.is_ok()), "{reveals:?}");
    b.advance(&m, 0).await.unwrap();
    let g = b.await_gate(&m, 0).await.unwrap();
    assert_eq!((g.beat, g.gate_reached), (1, true));
    cleanup(&b, &m).await;
}

/// A receiver for the bridge's pushed events (`POST /internal/v1/chain-events`): on `addr` (an external bridge must
/// push there) or an ephemeral port with the reference bridge pushing to it.
async fn events_sink(addr: Option<&str>, rb: Option<&Arc<RefBridge>>) -> tokio::sync::mpsc::UnboundedReceiver<arena_gateway::chain::ChainEvent> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let tok = token_bytes();
    let h = move |headers: axum::http::HeaderMap, axum::Json(v): axum::Json<Value>| {
        let tx = tx.clone();
        let ok = arena_gateway::auth::bearer(&headers).is_some_and(|t| t.as_bytes() == tok.as_slice());
        async move {
            if !ok {
                return axum::http::StatusCode::UNAUTHORIZED;
            }
            let all = if v.is_array() { v.as_array().unwrap().clone() } else { vec![v] };
            for e in all {
                match arena_gateway::chain::wire::event_of(&e) {
                    Some(x) => {
                        let _ = tx.send(x);
                    }
                    None => return axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                }
            }
            axum::http::StatusCode::OK
        }
    };
    let l = tokio::net::TcpListener::bind(addr.unwrap_or("127.0.0.1:0")).await.unwrap();
    let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let r = axum::Router::new().route("/internal/v1/chain-events", axum::routing::post(h));
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    if let Some(rb) = rb {
        rb.push_events_to(url, Secret::new(TOKEN));
    }
    rx
}

/// bridge-api v1.2: the `World` carries `deadline_slot` / `slot` / `slot_ms` / `over`; `final_alive` must name 3
/// slots inside `agent_mask`, all < 12 (else `GateBadArg` before any transaction); `create.seats` rules; `abort` ends
/// the match (`over = 2`, decisions refused, a gate wait returns at once, M6) and pushes `Aborted`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn contract_v1_2_world_fields_final_alive_and_abort() {
    use arena_gateway::chain::SeatSpec;
    let (b, rb) = target().await;
    let gw = std::env::var("ARENA_BRIDGE_CONTRACT_GATEWAY").ok();
    let push = external().is_none() || gw.is_some();
    let mut events = if push { Some(events_sink(gw.as_deref(), rb.as_ref()).await) } else { None };
    let sd = || external().is_none().then(|| seed(12));
    let fin = |agent_mask: u16, fa: u16| MatchSpec { agent_mask, window_ms: 10_000, seed: sd(), final_alive: Some(fa), ..Default::default() };
    for (am, fa, why) in [(0b11u16, 0b11u16, "2 slots"), (0b1111, 0b1111, "4 slots"), (0x0FFF, 0b11 | 1 << 12, "a slot ≥ 12"), (0b111, 0b1011, "a slot outside agent_mask")] {
        let r = b.create_match(&fin(am, fa)).await;
        assert_eq!(r.err(), Some(ChainError::GateBadArg), "final_alive {fa:#b} ({why}): refused before any transaction");
    }
    let seats = |seats: Vec<SeatSpec>| MatchSpec { agent_mask: 0b11, window_ms: 10_000, seed: sd(), final_alive: None, seats };
    let cs = |slot: u8, c: &str| SeatSpec { slot, claim_key: None, callsign: Some(c.to_string()) };
    for (bad, why) in [(vec![cs(0, "no spaces")], "callsign charset"), (vec![cs(0, &"x".repeat(33))], "callsign > 32"), (vec![cs(5, "x")], "seat outside agent_mask"), (vec![SeatSpec { slot: 0, claim_key: Some([1; 32]), callsign: None }], "claim key without callsign")] {
        assert_eq!(b.create_match(&seats(bad)).await.err(), Some(ChainError::GateBadArg), "create.seats: {why}");
    }
    let ok = b.create_match(&seats(vec![cs(0, "house-bolt"), SeatSpec { slot: 1, claim_key: Some([2; 32]), callsign: Some("byte_7a1".into()) }])).await.unwrap();
    cleanup(&b, &ok).await;
    let m = b.create_match(&fin(0b111, 0b111)).await.unwrap();
    let w = b.read_world(&m).await.unwrap();
    assert!(w.deadline_slot > 0 && w.slot > 0 && w.slot_ms > 0, "v1.2 slot fields: deadline {} slot {} slot_ms {}", w.deadline_slot, w.slot, w.slot_ms);
    assert!(w.deadline_slot > w.slot, "beat 0's window is open");
    assert_eq!(w.over, 0);
    let t1 = b.abort(&m, "contract").await.unwrap();
    assert_eq!(b.abort(&m, "contract").await.unwrap(), t1, "abort is idempotent");
    assert_eq!(b.read_world(&m).await.unwrap().over, 2);
    let key = SaltKey::for_tests(28);
    let r = b.commit(&m, 0, 0, commitment(&m, 0, 0, Intent::AUTO.to_bytes(), &key.salt(&m, 0, 0))).await;
    assert!(matches!(r, Err(ChainError::GateOff) | Err(ChainError::MatchOver)), "decisions after an abort: {r:?}");
    // M6: a gate wait on an aborted match returns at once, even without the Aborted push
    let t0 = std::time::Instant::now();
    let g = b.await_gate(&m, 0).await;
    assert!(matches!(g, Err(ChainError::GateOff)), "{g:?}");
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
    match events.as_mut() {
        Some(rx) => loop {
            match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await {
                Ok(Some(arena_gateway::chain::ChainEvent::Aborted { m: k, .. })) if k == m => break,
                Ok(Some(_)) => continue,
                _ => panic!("no Aborted pushed for the aborted match"),
            }
        },
        None => eprintln!("Aborted push not checked (set ARENA_BRIDGE_CONTRACT_GATEWAY and the bridge's ARENA_GATEWAY_URL)"),
    }
}

/// A wrong token is a configuration error: `BridgeAuth` at once (no retries), never a transport hiccup or a seat
/// AUTO.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_token_fails_loudly() {
    let (url, rb) = match external() {
        Some((u, _)) => (u, None),
        None => {
            let (u, rb) = ref_bridge().await;
            (u, Some(rb))
        }
    };
    let b = client(&url, Secret::new(b"not-the-bridge-token-000000000"));
    let t0 = std::time::Instant::now();
    let r = b.create_match(&MatchSpec { agent_mask: 0b11, window_ms: 10_000, seed: None, final_alive: None, ..Default::default() }).await;
    assert_eq!(r.err(), Some(ChainError::BridgeAuth));
    assert!(t0.elapsed() < Duration::from_secs(2), "not retried: {:?}", t0.elapsed());
    if let Some(rb) = rb {
        assert_eq!(rb.applied.lock().unwrap().get("create"), None, "nothing applied");
    }
}

/// bridge-api v1.2 §4: every error name / code maps both ways (61xx, the reused 60xx, CommitMismatch).
#[test]
fn error_mapping_round_trip() {
    use arena_gateway::chain::wire::{error_json, error_of};
    let all = [
        ChainError::GateOff,
        ChainError::WrongBeat { expected: 7 },
        ChainError::NotAgentSeat,
        ChainError::SlotOut,
        ChainError::AlreadyCommitted,
        ChainError::CommitClosed,
        ChainError::NoCommit,
        ChainError::BadRevealHash,
        ChainError::RevealNotOpen,
        ChainError::AlreadyRevealed,
        ChainError::GateNotReached,
        ChainError::DecisionOpen,
        ChainError::MatchOver,
        ChainError::GateBadArg,
        ChainError::BadDropQueue,
        ChainError::Unauthorized,
        ChainError::InvalidSlot,
        ChainError::SlotNotAlive,
        ChainError::InvalidChampion,
        ChainError::AlreadyJoined,
        ChainError::BadArenaState,
        ChainError::SessionInvalid,
        ChainError::CommitMismatch { existing: None },
        ChainError::CommitMismatch { existing: Some([5; 32]) },
        ChainError::UnknownMatch,
    ];
    for e in all {
        assert_eq!(error_of(&error_json(&e)), e, "{e:?}");
        if let Some(c) = e.code() {
            // by code alone (a bridge that sends only the code)
            let mut v = json!({"error": {"code": c}});
            if let ChainError::WrongBeat { expected } = e {
                v["error"]["expected"] = expected.into();
            }
            assert_eq!(error_of(&v), e, "code {c}");
        }
    }
    let codes: Vec<u32> = [ChainError::SessionInvalid, ChainError::Unauthorized, ChainError::SlotNotAlive, ChainError::InvalidChampion, ChainError::MatchOver, ChainError::BadDropQueue].iter().map(|e| e.code().unwrap()).collect();
    assert_eq!(codes, [6027, 6000, 6006, 6011, 6112, 6114]);
    assert_eq!(ChainError::CommitMismatch { existing: None }.code(), None, "the bridge's own error: name only");
    // M4: the name is authoritative over a conflicting code
    assert_eq!(error_of(&json!({"error": {"code": 6104, "name": "CommitMismatch"}})), ChainError::CommitMismatch { existing: None });
    assert_eq!(error_of(&json!({"error": {"code": 6105, "name": "SlotOut"}})), ChainError::SlotOut);
    assert_eq!(error_of(&json!({"error": {"code": 6105, "name": "SomethingNew"}})), ChainError::CommitClosed, "unknown name: the code");
}
