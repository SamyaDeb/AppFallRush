//! W2a end to end over real sockets: a Final-only world with house seats driven through the internal API, the
//! spectator WebSocket (with resume by beat), `/replay` re-run byte-exact against the frames that were streamed,
//! StateViews valid against the schema, auth on internal routes.
use arena_gateway::arena::Pacing;
use arena_gateway::auth::Secret;
use arena_gateway::chain::mock::MockChain;
use arena_gateway::commit::SaltKey;
use arena_gateway::config::Config;
use arena_gateway::frames;
use arena_gateway::http::{router, App};
use arena_gateway::sim::{MapSet, MatchSetup, Sim};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &str = "test-service-token-0123456789";

fn maps() -> Arc<MapSet> {
    Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap())
}

pub async fn serve(deadline_ms: u64) -> String {
    let maps = maps();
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

fn validator() -> jsonschema::Validator {
    let s: Value = serde_json::from_str(&std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/stateview.json")).unwrap()).unwrap();
    jsonschema::draft202012::new(&s).unwrap()
}

fn assert_valid(v: &Value) {
    let errs: Vec<String> = validator().iter_errors(v).map(|e| format!("{e} at {}", e.instance_path())).collect();
    assert!(errs.is_empty(), "{errs:#?}\n{v}");
    assert!(serde_json::to_vec(v).unwrap().len() <= 8 * 1024, "view > 8 KB");
}

/// A scripted house runner: per beat, pick from legal_intents (cycling), naming the first rival for rival intents.
async fn house(base: String, world: String, seat: String, n: usize) -> u32 {
    let c = reqwest::Client::new();
    let url = format!("http://{base}/internal/v1/worlds/{world}/seats/{seat}");
    let mut acts = 0u32;
    for k in 0.. {
        let s: Value = c.get(format!("{url}/state")).bearer_auth(TOKEN).send().await.unwrap().json().await.unwrap();
        if s["status"] == "finished" || s["phase"] == "spectating" {
            break;
        }
        if s["phase"] != "decide" || s["you"]["alive"] == false {
            tokio::time::sleep(Duration::from_millis(5)).await;
            continue;
        }
        let legal = s["legal_intents"].as_array().unwrap();
        let l = &legal[(k + n) % legal.len()];
        let rival = s["rivals"].as_array().unwrap().iter().find(|r| r["is_you"] == false && r["alive"] == true && r["kind"] != "BOT").map(|r| r["id"].as_str().unwrap().to_string());
        let arg = match l["arg_kind"].as_str().unwrap() {
            "rival" => rival,
            "region" => Some(["N", "CENTER", "SW"][k % 3].into()),
            "shelf" => Some("upper".into()),
            "route" => Some(["fast", "safe", "left"][k % 3].into()),
            "side" => Some("left".into()),
            "star" => Some(["golden", "nearest"][k % 2].into()),
            _ => Some("{{arg}}".into()), // unrendered Byte placeholder: tolerated as none
        };
        let r: Value = c.post(format!("{url}/act")).bearer_auth(TOKEN).json(&json!({"intent": l["name"], "arg": arg, "thought": "testing"})).send().await.unwrap().json().await.unwrap();
        assert!(r["error"].is_null(), "{}", r["error"]);
        assert_valid(&r);
        acts += 1;
    }
    acts
}

async fn ws_collect(base: &str, world: &str, from: Option<u32>, stop: impl Fn(&Value) -> bool) -> Vec<Value> {
    let url = match from {
        Some(b) => format!("ws://{base}/v1/watch/{world}?from_beat={b}"),
        None => format!("ws://{base}/v1/watch/{world}"),
    };
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    let mut out = Vec::new();
    while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_secs(60), ws.next()).await {
        if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
            let v: Value = serde_json::from_str(&t).unwrap();
            let done = stop(&v);
            out.push(v);
            if done {
                break;
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn final_only_house_world_end_to_end() {
    let base = serve(400).await;
    let c = reqwest::Client::new();
    // auth on internal routes
    let r = c.post(format!("http://{base}/internal/v1/worlds")).json(&json!({"rounds": "final_only"})).send().await.unwrap();
    assert_eq!(r.status(), 401);
    let r = c.post(format!("http://{base}/internal/v1/worlds")).bearer_auth("wrong-token-wrong-token-xx").json(&json!({})).send().await.unwrap();
    assert_eq!(r.status(), 401);
    let seed = hex::encode([7u8; 32]);
    let w: Value = c.post(format!("http://{base}/internal/v1/worlds")).bearer_auth(TOKEN).json(&json!({"rounds": "final_only", "seed": seed})).send().await.unwrap().json().await.unwrap();
    let id = w["id"].as_str().unwrap().to_string();
    let seats: Vec<String> = w["seats"].as_array().unwrap().iter().filter(|s| s["kind"] == "HOUSE").map(|s| s["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(seats.len(), 3, "final_only: three house finalists");
    assert_eq!(c.get(format!("http://{base}/internal/v1/worlds/nope/seats/x/state")).bearer_auth(TOKEN).send().await.unwrap().status(), 404);

    let spect = tokio::spawn({
        let (b, i) = (base.clone(), id.clone());
        async move { ws_collect(&b, &i, Some(0), |v| v["t"] == "event" && v["kind"] == "champion").await }
    });
    let runners: Vec<_> = seats.iter().enumerate().map(|(n, s)| tokio::spawn(house(base.clone(), id.clone(), s.clone(), n))).collect();
    let mut acts = 0;
    for r in runners {
        acts += r.await.unwrap();
    }
    let msgs = spect.await.unwrap();
    assert!(acts > 5, "house seats acted {acts} times");

    // replay: seed + setup + applied intents → the same hashes, and the same frames that were streamed
    let rp: Value = c.get(format!("http://{base}/replay/{id}")).send().await.unwrap().json().await.unwrap();
    for _ in 0..200 {
        if rp["finished"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let rp: Value = c.get(format!("http://{base}/replay/{id}")).send().await.unwrap().json().await.unwrap();
    assert_eq!(rp["finished"], true);
    assert_eq!(rp["core_version"], 3);
    let seed: [u8; 32] = hex::decode(rp["seed"].as_str().unwrap()).unwrap().try_into().unwrap();
    let setup = MatchSetup { seed, agent_mask: rp["setup"]["agent_mask"].as_u64().unwrap() as u16, final_alive: rp["setup"]["final_alive"].as_u64().map(|x| x as u16) };
    let mut sim = Sim::new_match(maps(), setup);
    let mut replayed: Vec<String> = Vec::new();
    let beats = rp["beats"].as_array().unwrap();
    let mut decided = 0;
    for b in beats {
        let beat = b["beat"].as_u64().unwrap() as u32;
        assert_eq!(sim.w.tick as u64, b["start_tick"].as_u64().unwrap(), "beat {beat}");
        let raw = hex::decode(b["intents"].as_str().unwrap()).unwrap();
        let rec: [[u8; 2]; 12] = core::array::from_fn(|s| [raw[2 * s], raw[2 * s + 1]]);
        if rec.iter().any(|r| *r != [0, 0xFF]) {
            decided += 1;
        }
        sim.drops = hex::decode(b["drops"].as_str().unwrap()).unwrap();
        sim.drop_cut = b["drop_cut"].as_u64().unwrap() as usize;
        sim.set_records(rec);
        sim.run_beat(|s, _| replayed.push(frames::frame(s, beat, false).to_string()));
        assert_eq!(format!("{:016x}", sim.hash()), b["hash"].as_str().unwrap(), "beat {beat}");
        assert_eq!(b["verified"], true, "beat {beat} verified against the chain");
    }
    assert!(sim.done(), "the replay reaches the champion");
    println!("final_only: {} beats ({decided} with intents), {} ticks, {acts} house acts, {} spectator messages, champion slot {}", beats.len(), sim.w.tick, msgs.len(), sim.w.dir.champion);
    assert!(decided > 0, "some beats carried non-AUTO intents");
    let streamed: Vec<String> = msgs.iter().filter(|v| v["t"] == "frame").map(|v| v.to_string()).collect();
    assert_eq!(streamed.len(), replayed.len(), "one frame per tick, nothing lost");
    assert!(streamed == replayed, "streamed frames = replayed frames, byte for byte");
    assert_eq!(msgs[0]["t"], "snapshot");
    assert!(msgs.iter().any(|v| v["t"] == "verify" && v["ok"] == true));
    assert!(msgs.iter().any(|v| v["t"] == "frame" && v.get("lids").is_some()), "Lid Flip frames carry lid states");
    assert!(msgs.iter().any(|v| v["t"] == "chain" && v["kind"] == "advance"));

    // resume by beat: snapshot, then only messages of beats ≥ from
    let last = beats.last().unwrap()["beat"].as_u64().unwrap() as u32;
    let from = last.saturating_sub(3);
    let r = ws_collect(&base, &id, Some(from), |v| v["t"] == "event" && v["kind"] == "champion").await;
    assert_eq!(r[0]["t"], "snapshot");
    assert!(r[1..].iter().filter(|v| v["t"] == "frame").all(|v| v["beat"].as_u64().unwrap() as u32 >= from));
    let first = r.iter().find(|v| v["t"] == "frame").unwrap();
    assert_eq!(first["beat"].as_u64().unwrap() as u32, from);

    // a finished seat keeps returning its final state (HTTP 200, readable error on act)
    let s = &seats[0];
    let v: Value = c.post(format!("http://{base}/internal/v1/worlds/{id}/seats/{s}/act")).bearer_auth(TOKEN).json(&json!({"intent": "hold_ground"})).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["status"], "finished");
    assert!(v["error"].as_str().unwrap().contains("over"));
    assert_valid(&v);
    let worlds: Value = c.get(format!("http://{base}/v1/worlds")).send().await.unwrap().json().await.unwrap();
    assert_eq!(worlds[0]["id"], id);
    let m = c.get(format!("http://{base}/metrics")).send().await.unwrap();
    assert_eq!(m.headers()["content-type"], "text/plain; version=0.0.4");
    assert!(m.text().await.unwrap().contains("arena_p0_total 0"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_intents_get_readable_errors() {
    let base = serve(2_000).await;
    let c = reqwest::Client::new();
    let w: Value = c.post(format!("http://{base}/internal/v1/worlds")).bearer_auth(TOKEN).json(&json!({"rounds": "final_only", "seed": hex::encode([3u8; 32])})).send().await.unwrap().json().await.unwrap();
    let id = w["id"].as_str().unwrap();
    let seat = w["seats"][0]["id"].as_str().unwrap();
    let url = format!("http://{base}/internal/v1/worlds/{id}/seats/{seat}");
    // wait for the first decision beat
    let mut s: Value = Value::Null;
    for _ in 0..500 {
        s = c.get(format!("{url}/state")).bearer_auth(TOKEN).send().await.unwrap().json().await.unwrap();
        if s["phase"] == "decide" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(s["phase"], "decide");
    assert_valid(&s);
    for (body, needle) in [
        (json!({"intent": "fly"}), "unknown intent"),
        (json!({"intent": "take_route", "arg": "fast"}), "not legal in this round"),
        (json!({"intent": "hunt"}), "needs a rival id"),
        (json!({"intent": "hunt", "arg": seat}), "needs a rival id"),
        (json!({"intent": "go_region", "arg": "UP"}), "needs one of"),
        (json!({"intent": "hold_ground", "beat": 0}), "already closed"),
    ] {
        let r = c.post(format!("{url}/act")).bearer_auth(TOKEN).json(&body).send().await.unwrap();
        assert_eq!(r.status(), 200, "{body}");
        let v: Value = r.json().await.unwrap();
        assert!(v["error"].as_str().is_some_and(|e| e.contains(needle)), "{body}: {}", v["error"]);
        assert_valid(&v);
    }
}

/// W2b: all 4 rounds, all-agent League (12 house seats, D-A1-1) through the server: every beat verified against the
/// chain, the views of every mode valid against the schema and carrying that mode's facts, the normal ladder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_all_agent_league_through_the_server() {
    let base = serve(150).await;
    let c = reqwest::Client::new();
    let w: Value = c.post(format!("http://{base}/internal/v1/worlds")).bearer_auth(TOKEN).json(&json!({"rounds": "full", "seed": hex::encode([21u8; 32])})).send().await.unwrap().json().await.unwrap();
    let id = w["id"].as_str().unwrap().to_string();
    let seats: Vec<String> = w["seats"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(seats.len(), 12);
    assert!(w["seats"].as_array().unwrap().iter().all(|s| s["kind"] == "HOUSE"), "all-agent roster");
    // four scripted runners; the other eight seats play AUTO at the deadline
    let runners: Vec<_> = seats.iter().take(4).enumerate().map(|(n, s)| tokio::spawn(house(base.clone(), id.clone(), s.clone(), n))).collect();
    // an observer samples a view per mode
    let obs = tokio::spawn({
        let (base, id, seat) = (base.clone(), id.clone(), seats[11].clone());
        async move {
            let c = reqwest::Client::new();
            let mut seen: std::collections::BTreeMap<String, Value> = Default::default();
            loop {
                let v: Value = c.get(format!("http://{base}/internal/v1/worlds/{id}/seats/{seat}/state")).bearer_auth(TOKEN).send().await.unwrap().json().await.unwrap();
                if v["status"] == "finished" {
                    seen.insert("ended".into(), v);
                    break;
                }
                // any phase (the observer's own seat may be out early); the first view of each mode
                if v["mode"] != "none" && v["round_facts"].get(v["mode"].as_str().unwrap()).is_some() {
                    seen.entry(v["mode"].as_str().unwrap().to_string()).or_insert(v);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            seen
        }
    });
    for r in runners {
        r.await.unwrap();
    }
    let seen = obs.await.unwrap();
    for (m, v) in &seen {
        assert_valid(v);
        if m != "ended" {
            assert!(v["round_facts"].get(m.as_str()).is_some(), "{m}: {}", v["round_facts"]);
        }
    }
    assert!(seen.contains_key("race") && seen.contains_key("survival"), "{:?}", seen.keys());
    let race = &seen["race"]["round_facts"]["race"];
    assert!(race["next_checkpoint"]["distance_m"].as_f64().is_some(), "{race}");
    let surv = &seen["survival"]["round_facts"]["survival"];
    assert!(surv["goo"]["height_m"].as_f64().is_some(), "{surv}");
    if let Some(sk) = seen.get("skill") {
        assert!(sk["round_facts"]["skill"]["stars"].is_array());
    }
    let rp: Value = c.get(format!("http://{base}/replay/{id}")).send().await.unwrap().json().await.unwrap();
    let beats = rp["beats"].as_array().unwrap();
    assert!(beats.iter().all(|b| b["verified"] == true), "every beat verified against the chain");
    println!("full all-agent League: {} beats, modes seen {:?}", beats.len(), seen.keys().collect::<Vec<_>>());
}
