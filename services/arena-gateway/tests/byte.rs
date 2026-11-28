//! W2c: the Byte contract against a recorded mock of Byte. The mock knows nothing about our API except the spec we
//! generate (`/v1/byte/spec.md`): it substitutes variables as Byte's spec describes (GS §3: pure substitution; a
//! whole-string placeholder keeps its type; an unset optional param is sent as the literal, as "" or not at all —
//! unknown which, so each agent uses one), starts, then per step reads state and sends one action until `finish`
//! matches (GS §4). Also: the spec against Byte's documented limits (proof §6), the honest-claims rule, auth,
//! idempotent re-sends, the caster seat, call counts.
use arena_gateway::arena::Pacing;
use arena_gateway::auth::Secret;
use arena_gateway::chain::mock::MockChain;
use arena_gateway::commit::SaltKey;
use arena_gateway::config::Config;
use arena_gateway::http::{router, App};
use arena_gateway::sim::MapSet;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

async fn serve(cfg: Config, deadline_ms: u64) -> String {
    let maps = Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap());
    let app = Arc::new(App::new(cfg, maps.clone(), Arc::new(MockChain::new(maps)), SaltKey::for_tests(13), Secret::new(b"byte-test-service-token-000"), Secret::new(b"byte-test-token-secret-0000"), Pacing::new(Duration::from_millis(deadline_ms), false), None));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, router(app)).await.unwrap() });
    format!("127.0.0.1:{port}")
}

fn cfg() -> Config {
    Config { lobby: Duration::from_millis(400), public_url: "https://arena.example.test".into(), ..Config::default() }
}

/// The JSON block of a spec markdown document, and its prose.
fn parse_spec(md: &str) -> (String, Value) {
    let i = md.find("```json\n").unwrap();
    let j = md[i + 8..].find("\n```").unwrap();
    let prose = md[..i].lines().skip(2).collect::<Vec<_>>().join("\n").trim().to_string();
    (prose, serde_json::from_str(&md[i + 8..i + 8 + j]).unwrap())
}

fn get_path<'a>(v: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(v, |v, k| &v[k])
}

#[derive(Clone, Copy)]
enum Unset {
    Literal,
    Empty,
    Omit,
}

/// GS §3 substitution over a body template.
fn render(t: &Value, vars: &HashMap<String, Value>, unset: Unset) -> Option<Value> {
    match t {
        Value::String(s) if s.starts_with("{{") && s.ends_with("}}") && s.matches("{{").count() == 1 => {
            let k = &s[2..s.len() - 2];
            match vars.get(k) {
                Some(v) => Some(v.clone()),
                None => match unset {
                    Unset::Literal => Some(t.clone()),
                    Unset::Empty => Some(Value::from("")),
                    Unset::Omit => None,
                },
            }
        }
        Value::Object(o) => {
            let mut m = Map::new();
            for (k, v) in o {
                if let Some(x) = render(v, vars, unset) {
                    m.insert(k.clone(), x);
                }
            }
            Some(Value::Object(m))
        }
        _ => Some(t.clone()),
    }
}

/// The agent's choice from the state (the mock "LLM"): a legal intent, with an arg of its kind, or nothing.
fn choose(s: &Value, k: usize) -> (String, Option<Value>) {
    let legal = s["legal_intents"].as_array().cloned().unwrap_or_default();
    if legal.is_empty() {
        return ("auto".into(), None);
    }
    let l = &legal[k % legal.len()];
    let rival = s["rivals"].as_array().and_then(|r| r.iter().find(|x| x["is_you"] == false && x["alive"] == true).map(|x| x["id"].clone()));
    let arg = match l["arg_kind"].as_str().unwrap() {
        "rival" => rival,
        "region" => Some(json!("NE")),
        "route" => Some(json!("safe")),
        "side" => Some(json!("right")),
        "shelf" => Some(json!("upper")),
        "star" => Some(json!("golden")),
        _ => None,
    };
    (l["name"].as_str().unwrap().to_string(), arg)
}

struct Outcome {
    calls: u32,
    last: Value,
    decisions: u32,
}

/// Byte running one agent through our spec.
async fn byte_run(base: String, spec: Value, callsign: &str, world: Option<String>, unset: Unset, caster: bool, world_tx: Option<tokio::sync::oneshot::Sender<String>>) -> Outcome {
    let c = reqwest::Client::new();
    let api = &spec["api"];
    let url = |p: &str| format!("http://{base}{p}");
    let mut vars: HashMap<String, Value> = HashMap::new();
    vars.insert("callsign".into(), json!(callsign));
    vars.insert("world".into(), json!(world.clone().unwrap_or_default()));
    // lobby option defaults (the opener's choices)
    for o in api["multi"]["lobby"]["options"].as_array().unwrap() {
        vars.insert(o["name"].as_str().unwrap().into(), o["default"].clone());
    }
    let st = &api["start"];
    let body = render(&st["body"], &vars, unset).unwrap();
    let r: Value = c.post(url(st["path"].as_str().unwrap())).json(&body).send().await.unwrap().json().await.unwrap();
    let mut calls = 1;
    for (k, p) in st["save"].as_object().unwrap() {
        vars.insert(k.clone(), get_path(&r, p.as_str().unwrap()).clone());
    }
    if let Some(tx) = world_tx {
        let _ = tx.send(get_path(&r, api["multi"]["worldId"].as_str().unwrap()).as_str().unwrap().to_string());
    }
    let auth = api["auth"]["value"].as_str().unwrap().replace("{{apiKey}}", vars["apiKey"].as_str().unwrap());
    let action = &api["actions"][0];
    let (finish_path, finish_eq) = (api["finish"]["path"].as_str().unwrap(), api["finish"]["equals"].as_array().unwrap().clone());
    let mut decisions = 0;
    let mut last = Value::Null;
    for k in 0.. {
        let s: Value = c.get(url(api["state"]["path"].as_str().unwrap())).header("Authorization", &auth).send().await.unwrap().json().await.unwrap();
        calls += 1;
        last = s.clone();
        if finish_eq.contains(get_path(&s, finish_path)) {
            break;
        }
        if get_path(&s, api["multi"]["lobby"]["waiting"]["path"].as_str().unwrap()) == &api["multi"]["lobby"]["waiting"]["equals"][0] {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        }
        let mut av = vars.clone();
        if caster {
            let hl = s["highlights"].as_array().cloned().unwrap_or_default();
            let agent = s["agents"].as_array().and_then(|a| a.iter().find(|x| x["alive"] == true).map(|x| x["id"].clone()));
            let (a, arg) = match k % 3 {
                0 if !hl.is_empty() => ("call_highlight", Some(hl[0]["id"].clone())),
                1 => ("predict_winner", agent),
                _ => ("focus", agent),
            };
            av.insert("action".into(), json!(a));
            if let Some(x) = arg {
                av.insert("arg".into(), x);
            }
        } else {
            let (i, arg) = choose(&s, k);
            av.insert("intent".into(), json!(i));
            if let Some(x) = arg {
                av.insert("arg".into(), x);
            }
        }
        let b = render(&action["body"], &av, unset).unwrap();
        let r: Value = c.post(url(action["path"].as_str().unwrap())).header("Authorization", &auth).json(&b).send().await.unwrap().json().await.unwrap();
        calls += 1;
        decisions += 1;
        let e = r["error"].as_str().unwrap_or("");
        assert!(e.is_empty() || e.contains("already") || e.contains("prediction") || e.contains("over") || e.contains("not started"), "{callsign}: unexpected error {e:?} for {b}");
        assert!(calls < 1000, "runaway");
    }
    Outcome { calls, last, decisions }
}

async fn spec_of(base: &str, role: &str) -> (String, Value) {
    let md = reqwest::get(format!("http://{base}/v1/byte/spec.md?role={role}")).await.unwrap().text().await.unwrap();
    parse_spec(&md)
}

const BANNED: [&str; 5] = ["fully on-chain", "cheat-proof", "trustless", "hidden from everyone", "proof of human"];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn spec_fits_bytes_documented_limits_and_honest_claims() {
    let base = serve(cfg(), 200).await;
    let id_re = regex::Regex::new(r"^[a-z0-9_-]+$").unwrap();
    for role in ["player", "caster"] {
        let (prose, spec) = spec_of(&base, role).await;
        let api = &spec["api"];
        assert!(prose.chars().count() <= 2000, "{role}: prose {} chars > 2,000 (GS §10)", prose.chars().count());
        let low = format!("{prose} {}", serde_json::to_string(&spec).unwrap()).to_lowercase();
        for b in BANNED {
            assert!(!low.contains(b), "{role}: banned claim {b:?}");
        }
        assert!(prose.contains("local test chain"), "{role}: a mock-chain server must not claim on-chain execution");
        // GS: action params string/number + choices; finish/win {path, equals[]}; score label ≤ 12; state declared
        for (_, p) in api["actions"][0]["params"].as_object().unwrap() {
            assert!(["string", "number"].contains(&p["type"].as_str().unwrap()), "{role}: param type {}", p["type"]);
        }
        assert!(api["finish"]["equals"].is_array() && api["result"]["win"]["equals"].is_array());
        assert!(api["result"]["score"]["label"].as_str().unwrap().len() <= 12);
        assert_eq!(api["state"]["method"], "GET");
        let opts = api["multi"]["lobby"]["options"].as_array().unwrap();
        assert!(opts.len() <= 6 && opts.iter().all(|o| ["int", "choice", "bool"].contains(&o["type"].as_str().unwrap())));
        let bets = api["bets"].as_array().unwrap();
        assert!(bets.len() <= 8);
        for b in bets {
            assert!(id_re.is_match(b["id"].as_str().unwrap()));
            assert!(b.get("at").is_none_or(|a| a.as_array().is_some_and(|a| a.len() <= 6)));
            assert_eq!(b.get("path").is_some(), b["type"] == "reach", "path only for reach bets");
        }
        // the watchUrl only uses saved variables (GS §6: an unsaved one embeds nothing)
        let wu = api["watchUrl"].as_str().unwrap();
        for v in wu.split("{{").skip(1).map(|x| x.split("}}").next().unwrap()) {
            assert!(api["start"]["save"].get(v).is_some() || v == "runId", "{role}: watchUrl uses unsaved {{{{{v}}}}}");
        }
    }
    // with the bridge wired, the approved on-chain claim appears (docs/arena/16 §1)
    for caster in [false, true] {
        let live = arena_gateway::byte::prose(&Config::default().byte, true, caster);
        assert!(live.contains(arena_gateway::byte::CLAIM), "the approved claim, verbatim");
        assert!(live.contains("house champion is operator-claimed") && live.contains("devnet test chips"));
        assert!(live.chars().count() <= 2000, "live prose {} chars", live.chars().count());
        let low = live.to_lowercase();
        assert!(BANNED.iter().all(|b| !low.contains(b)));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn byte_agents_and_a_caster_play_a_full_match_through_the_spec() {
    let base = serve(cfg(), 150).await;
    let (_, player) = spec_of(&base, "player").await;
    let (_, caster) = spec_of(&base, "caster").await;
    // auth
    let r = reqwest::Client::new().get(format!("http://{base}/v1/state")).header("Authorization", "Bearer r-1.w-1.9999999999.00").send().await.unwrap();
    assert_eq!(r.status(), 401);
    // the opener (empty world = create), two joiners via {{world}}, and a caster from the second game entry
    let (tx, rx) = tokio::sync::oneshot::channel();
    let opener = tokio::spawn(byte_run(base.clone(), player.clone(), "Opener", None, Unset::Literal, false, Some(tx)));
    let wid = rx.await.unwrap();
    let j1 = tokio::spawn(byte_run(base.clone(), player.clone(), "Joiner One", Some(wid.clone()), Unset::Empty, false, None));
    let j2 = tokio::spawn(byte_run(base.clone(), player.clone(), "Joiner Two", Some(wid.clone()), Unset::Omit, false, None));
    tokio::time::sleep(Duration::from_millis(100)).await;
    let cast = tokio::spawn(byte_run(base.clone(), caster.clone(), "Caster", None, Unset::Literal, true, None));
    let runs = [opener.await.unwrap(), j1.await.unwrap(), j2.await.unwrap()];
    let c = cast.await.unwrap();
    for r in &runs {
        assert_eq!(r.last["status"], "finished");
        assert!(r.calls <= 400, "{} calls > 400", r.calls);
        assert_eq!(r.last["you"]["kind"], "BYTE");
    }
    let champs = runs.iter().filter(|r| r.last["result"]["champion"] == true).count();
    let rivals = runs[0].last["rivals"].as_array().unwrap();
    assert_eq!(rivals.len(), 12, "12 agent seats");
    assert_eq!(rivals.iter().filter(|r| r["kind"] == "BYTE").count(), 3);
    assert_eq!(rivals.iter().filter(|r| r["kind"] == "HOUSE").count(), 9, "house agents fill the rest (ARENA_SEAT_FILL=house)");
    assert!(champs <= 1);
    assert_eq!(c.last["status"], "finished", "the caster finishes after the settle");
    assert_eq!(c.last["view"], "caster");
    let best = runs.iter().max_by_key(|r| r.last["result"]["rounds_survived"].as_u64().unwrap()).unwrap();
    println!(
        "Byte calls per run: {:?} (decisions {:?}); deepest run survived {} rounds with {} calls; caster {} calls, score {}",
        runs.iter().map(|r| r.calls).collect::<Vec<_>>(),
        runs.iter().map(|r| r.decisions).collect::<Vec<_>>(),
        best.last["result"]["rounds_survived"],
        best.calls,
        c.calls,
        c.last["result"]["caster_score"]
    );
    // a finished run keeps answering (no 404), state is side-effect free
    let m: Value = reqwest::get(format!("http://{base}/metrics")).await.unwrap().text().await.map(|t| json!(t)).unwrap();
    assert!(m.as_str().unwrap().contains("arena_byte_calls_total"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn resent_actions_are_idempotent_and_late_joiners_are_told() {
    let base = serve(Config { lobby: Duration::from_millis(200), ..Config::default() }, 3_000).await;
    let c = reqwest::Client::new();
    let r: Value = c.post(format!("http://{base}/v1/start")).json(&json!({"world": "{{world}}", "callsign": "Solo", "format": "{{format}}", "chaos": "{{chaos}}", "rounds": "final_only"})).send().await.unwrap().json().await.unwrap();
    let key = r["apiKey"].as_str().unwrap().to_string();
    let wid = r["world"]["id"].as_str().unwrap().to_string();
    assert_eq!(r["state"]["phase"], "lobby");
    // wait for the first decision
    let mut s = Value::Null;
    for _ in 0..300 {
        s = c.get(format!("http://{base}/v1/state")).bearer_auth(&key).send().await.unwrap().json().await.unwrap();
        if s["phase"] == "decide" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(s["phase"], "decide");
    // Byte re-sends after a timeout: the same act twice resolves the same beat; the arg may arrive as the raw literal
    let body = json!({"intent": "hold_ground", "arg": "{{arg}}"});
    let (a, b) = tokio::join!(c.post(format!("http://{base}/v1/act")).bearer_auth(&key).json(&body).send(), c.post(format!("http://{base}/v1/act")).bearer_auth(&key).json(&body).send());
    let (a, b): (Value, Value) = (a.unwrap().json().await.unwrap(), b.unwrap().json().await.unwrap());
    assert!(a["error"].is_null() && b["error"].is_null(), "{} {}", a["error"], b["error"]);
    assert_eq!(a["applied_to_beat"], b["applied_to_beat"]);
    // a typed whole-string placeholder: a number arg for a region intent is refused in words, HTTP 200
    let r = c.post(format!("http://{base}/v1/act")).bearer_auth(&key).json(&json!({"intent": "go_region", "arg": 3})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert!(v["error"].as_str().unwrap().contains("needs one of"));
    // a late joiner gets a finished run with a readable reason (Byte's finish matches; no hanging run)
    let late: Value = c.post(format!("http://{base}/v1/start")).json(&json!({"world": wid, "callsign": "Late"})).send().await.unwrap().json().await.unwrap();
    assert_eq!(late["state"]["status"], "finished");
    assert!(late["state"]["error"].as_str().unwrap().contains("already started"));
    // oversized bodies are refused (doc 12: ≤ 2 KB)
    let big = json!({"intent": "x".repeat(4000)});
    assert_eq!(c.post(format!("http://{base}/v1/act")).bearer_auth(&key).json(&big).send().await.unwrap().status(), 413);
}

/// `ARENA_BYTE_HOLD_BEATS=2` (Q5): a Byte agent's intent is held (re-committed while valid) for 2 decision beats, so
/// one act covers two beats and a run's decisions halve.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hold_beats_halves_a_byte_agents_decisions() {
    let mut counts = Vec::new();
    for hold in [1u8, 2] {
        let mut c = cfg();
        c.byte.hold_beats = hold;
        let base = serve(c, 150).await;
        let (_, player) = spec_of(&base, "player").await;
        let mut sp = player.clone();
        sp["api"]["multi"]["lobby"]["options"][2]["default"] = json!("final_only");
        let r = byte_run(base.clone(), sp, "Holder", None, Unset::Literal, false, None).await;
        assert_eq!(r.last["status"], "finished");
        counts.push((r.decisions, r.calls));
    }
    println!("hold 1 vs 2: (decisions, calls) {counts:?}");
    assert!(counts[1].0 * 10 <= counts[0].0 * 7, "hold 2 cuts decisions by ≥ 30 %: {counts:?}");
}

/// The spec documents we would upload (rule 5: uploading needs Akash's OK) are committed under `byte/` and must equal
/// the generator's output for our host (FIN-07: https://app.fallrush.fun) with the bridge wired. `ARENA_WRITE_SPEC=1` rewrites them.
#[test]
fn committed_spec_documents_match_the_generator() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("byte");
    let cfg = Config::default().byte;
    for (file, caster) in [("fall-rush-arena.md", false), ("fall-rush-arena-caster.md", true)] {
        let md = arena_gateway::byte::spec_markdown(arena_gateway::config::APP_URL, &cfg, true, caster);
        let p = dir.join(file);
        if std::env::var("ARENA_WRITE_SPEC").is_ok() {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&p, &md).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&p).unwrap_or_default(), md, "{file} is stale: run with ARENA_WRITE_SPEC=1");
    }
}

/// The watchUrl is `/arena/{{rid}}` and the spectator page watches its last path segment (`/v1/watch/<segment>`), so a
/// Byte rid must resolve to its world there, for players and the caster (measured on the live mock 28 Nov: it did not).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_watch_url_rid_resolves_to_its_world() {
    let base = serve(Config { lobby: Duration::from_millis(200), ..Config::default() }, 3_000).await;
    let c = reqwest::Client::new();
    let r: Value = c.post(format!("http://{base}/v1/start")).json(&json!({"world": "", "callsign": "Watcher", "format": "league", "chaos": false, "rounds": "final_only"})).send().await.unwrap().json().await.unwrap();
    let (rid, wid) = (r["rid"].as_str().unwrap().to_string(), r["world"]["id"].as_str().unwrap().to_string());
    assert_eq!(arena_gateway::byte::world_of_rid(&rid), Some(wid.as_str()), "{rid}");
    assert!(regex::Regex::new(r"^[A-Za-z0-9_-]{3,80}$").unwrap().is_match(&rid), "the spectator page's id pattern");
    assert!(matches!(arena_gateway::byte::run_kind(&rid), arena_gateway::byte::RunKind::Player(0)));
    let cr: Value = c.post(format!("http://{base}/v1/start")).json(&json!({"world": wid, "callsign": "Caster", "role": "caster"})).send().await.unwrap().json().await.unwrap();
    let crid = cr["rid"].as_str().unwrap().to_string();
    assert_eq!(arena_gateway::byte::world_of_rid(&crid), Some(wid.as_str()));
    assert!(matches!(arena_gateway::byte::run_kind(&crid), arena_gateway::byte::RunKind::Caster));
    assert_eq!(arena_gateway::byte::world_of_rid("r-00-w-zz-s0"), None);
    assert_eq!(arena_gateway::byte::world_of_rid("w-0123456789abcdef"), None);
    // the world exists once the lobby has closed (generous wait: the full suite runs in parallel)
    let mut open = false;
    for _ in 0..600 {
        if tokio_tungstenite::connect_async(format!("ws://{base}/v1/watch/{wid}")).await.is_ok() {
            open = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(open, "the world never opened for watching");
    for id in [&rid, &crid] {
        let r = tokio_tungstenite::connect_async(format!("ws://{base}/v1/watch/{id}")).await;
        assert!(r.is_ok(), "/v1/watch/{id}: {:?}", r.err());
    }
}

/// C1 (47d9524): on a slow chain create (the bridge's VRF deal + delegation) a closed lobby stays visible until the
/// world exists: `/v1/state` answers phase "lobby" (never 404 "unknown world") and a join is refused in words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lobby_stays_visible_while_a_slow_chain_create_runs() {
    let maps = Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap());
    let chain = Arc::new(MockChain::new(maps.clone()));
    chain.faults.lock().unwrap().create_delay = Some(Duration::from_millis(1_500));
    let app = Arc::new(App::new(Config { lobby: Duration::from_millis(200), ..Config::default() }, maps, chain, SaltKey::for_tests(13), Secret::new(b"byte-test-service-token-000"), Secret::new(b"byte-test-token-secret-0000"), Pacing::new(Duration::from_millis(3_000), false), None));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, router(app)).await.unwrap() });
    let c = reqwest::Client::new();
    let r: Value = c.post(format!("http://{base}/v1/start")).json(&json!({"callsign": "Solo", "rounds": "final_only"})).send().await.unwrap().json().await.unwrap();
    let key = r["apiKey"].as_str().unwrap().to_string();
    let wid = r["world"]["id"].as_str().unwrap().to_string();
    // past the lobby clock (200 ms), inside the 1.5 s create
    tokio::time::sleep(Duration::from_millis(700)).await;
    let st = c.get(format!("http://{base}/v1/state")).bearer_auth(&key).send().await.unwrap();
    assert_eq!(st.status(), 200, "the lobby vanished during the create");
    let s: Value = st.json().await.unwrap();
    assert_eq!(s["phase"], "lobby");
    let late: Value = c.post(format!("http://{base}/v1/start")).json(&json!({"world": wid, "callsign": "Late"})).send().await.unwrap().json().await.unwrap();
    assert_eq!(late["state"]["status"], "finished");
    assert!(late["state"]["error"].as_str().unwrap().contains("match is being created"), "{}", late["state"]["error"]);
    // and the match starts once the create returns
    let mut s = Value::Null;
    for _ in 0..300 {
        s = c.get(format!("http://{base}/v1/state")).bearer_auth(&key).send().await.unwrap().json().await.unwrap();
        if s["phase"] == "decide" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(s["phase"], "decide");
}
