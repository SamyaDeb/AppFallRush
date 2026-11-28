//! HTTP surface (`schema/internal-api.md`). W2a: internal house-seat API, spectator WebSocket with resume, `/replay`,
//! `/v1/worlds`, health and metrics. The Byte contract (`/v1/start`, `/v1/act`, `/v1/state`) is W2c.
//!
//! Errors in game calls are HTTP 200 with `error` set (doc 04 §5); only auth (401), unknown world/seat (404) and
//! malformed bodies (400/422, axum's) are non-200. No response, log line or message carries a secret.

use crate::arena::{self, ArenaWorld, NewWorld, Pacing, Rounds, Source};
use crate::auth::{bearer, new_id, Secret};
use crate::chain::ChainBridge;
use crate::commit::SaltKey;
use crate::config::Config;
use crate::roster::{self, Kind};
use crate::sim::MapSet;
use crate::view;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

pub struct App {
    pub cfg: Config,
    pub maps: Arc<MapSet>,
    pub chain: Arc<dyn ChainBridge>,
    pub salt: Arc<SaltKey>,
    pub service: Secret,
    pub worlds: RwLock<HashMap<String, Arc<ArenaWorld>>>,
    pub pacing: Pacing,
    /// Saved state (`ARENA_STATE_DIR`); `None` = in memory only (tests).
    pub store: Option<crate::store::Store>,
    /// HMAC key for Byte `apiKey`s (`ARENA_TOKEN_SECRET`).
    pub token: Secret,
    pub byte: crate::byte::ByteState,
    /// With `ARENA_CHAIN=bridge`: where pushed chain events go (the `HttpBridge`'s fan-out) and the bridge's token.
    pub chain_events: Option<(tokio::sync::broadcast::Sender<crate::chain::ChainEvent>, Secret)>,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(cfg: Config, maps: Arc<MapSet>, chain: Arc<dyn ChainBridge>, salt: SaltKey, service: Secret, token: Secret, pacing: Pacing, store: Option<crate::store::Store>) -> App {
        App { cfg, maps, chain, salt: Arc::new(salt), service, worlds: Default::default(), pacing, store, token, byte: Default::default(), chain_events: None }
    }
}

pub type AppRef = Arc<App>;

/// Long-poll cap for an act (≤ 11 s, under Byte's 12 s per call).
pub const ACT_WAIT: Duration = Duration::from_millis(11_000);

pub fn router(app: AppRef) -> Router {
    // Byte-facing routes: bodies ≤ 2 KB (doc 12 §2)
    let public = Router::new()
        .route("/v1/start", post(crate::byte::start))
        .route("/v1/act", post(crate::byte::act))
        .route("/v1/state", get(crate::byte::state))
        .layer(axum::extract::DefaultBodyLimit::max(2048));
    Router::new()
        .merge(public)
        .route("/v1/byte/spec.md", get(crate::byte::spec))
        .route("/healthz", get(healthz))
        .route("/metrics", get(metrics))
        .route("/v1/worlds", get(list_worlds))
        .route("/v1/watch/{id}", get(watch))
        .route("/replay/{id}", get(replay))
        .route("/internal/v1/worlds", post(create_world))
        .route("/internal/v1/chain-events", post(chain_events))
        .route("/internal/v1/worlds/{id}/events", get(sse))
        .route("/internal/v1/worlds/{id}/seats/{seat}/state", get(seat_state))
        .route("/internal/v1/worlds/{id}/seats/{seat}/act", post(seat_act))
        .route("/internal/v1/worlds/{id}/caster/act", post(house_caster_act))
        .route("/internal/v1/worlds/{id}/caster/state", get(house_caster_state))
        .layer(axum::middleware::map_response(cors))
        .with_state(app)
}

/// CORS for browser readers (the spectator page fetches `/replay`, `/v1/worlds`; doc 08 §1). No credentials.
async fn cors(mut r: Response) -> Response {
    r.headers_mut().insert(axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, axum::http::HeaderValue::from_static("*"));
    r
}

/// Resumes every saved world that has not finished (after a restart). Returns (resumed ids, refusals).
pub async fn resume(app: &AppRef) -> (Vec<String>, Vec<String>) {
    let Some(store) = app.store.clone() else { return (vec![], vec![]) };
    let (mut ok, mut bad) = (Vec::new(), Vec::new());
    for (h, log) in store.load_open() {
        match arena::restore(app.chain.as_ref(), app.maps.clone(), h, log, store.clone()).await {
            Ok((w, start)) => {
                ok.push(w.id.clone());
                app.worlds.write().unwrap().insert(w.id.clone(), w.clone());
                tokio::spawn(arena::drive_from(w, app.chain.clone(), app.salt.clone(), app.pacing.clone(), start));
            }
            Err(e) => bad.push(e),
        }
    }
    (ok, bad)
}

fn err(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({"error": msg}))).into_response()
}

fn service_ok(app: &App, h: &HeaderMap) -> bool {
    bearer(h).is_some_and(|t| app.service.matches(t))
}

pub fn world_of(app: &App, id: &str) -> Option<Arc<ArenaWorld>> {
    app.worlds.read().unwrap().get(id).cloned()
}

async fn healthz(State(app): State<AppRef>) -> Json<Value> {
    let ws = app.worlds.read().unwrap();
    let stalled: Vec<_> = ws.values().filter(|w| w.shared.lock().unwrap().stalled.is_some()).map(|w| w.id.clone()).collect();
    Json(json!({"ok": stalled.is_empty(), "worlds": ws.len(), "stalled": stalled, "chain": app.cfg.chain}))
}

/// Prometheus text exposition (doc 04 §11).
async fn metrics(State(app): State<AppRef>) -> Response {
    let ws = app.worlds.read().unwrap();
    let (mut beats, mut p0, mut clients, mut active, mut auto, mut live) = (0u64, 0u64, 0usize, 0usize, 0u64, 0u64);
    for w in ws.values() {
        let sh = w.shared.lock().unwrap();
        beats += sh.moves as u64;
        p0 += sh.p0 as u64;
        clients += w.spect.receiver_count();
        if sh.phase != arena::Phase::Ended {
            active += 1;
        }
        for r in &sh.log {
            live += r.live_mask.count_ones() as u64;
            auto += (0..12).filter(|s| r.live_mask >> s & 1 == 1 && rush_core::bots::intent::Intent::from_bytes(r.intents[*s]).is_auto()).count() as u64;
        }
    }
    let (byte_calls, byte_runs) = {
        let c = app.byte.calls.lock().unwrap();
        (c.values().map(|x| *x as u64).sum::<u64>(), c.len())
    };
    let body = format!(
        "# HELP arena_worlds_active Worlds not yet ended.\n# TYPE arena_worlds_active gauge\narena_worlds_active {active}\n\
# HELP arena_beats_total Beats resolved.\n# TYPE arena_beats_total counter\narena_beats_total {beats}\n\
# HELP arena_seat_beats_total Live agent seat-beats.\n# TYPE arena_seat_beats_total counter\narena_seat_beats_total {live}\n\
# HELP arena_auto_total Live seat-beats that played AUTO.\n# TYPE arena_auto_total counter\narena_auto_total {auto}\n\
# HELP arena_p0_total Preview/chain mismatches (the chain won).\n# TYPE arena_p0_total counter\narena_p0_total {p0}\n\
# HELP arena_frame_clients Spectator sockets.\n# TYPE arena_frame_clients gauge\narena_frame_clients {clients}\n\
# HELP arena_byte_calls_total Byte contract calls (start, act, state).\n# TYPE arena_byte_calls_total counter\narena_byte_calls_total {byte_calls}\n\
# HELP arena_byte_runs Byte runs seen.\n# TYPE arena_byte_runs gauge\narena_byte_runs {byte_runs}\n"
    );
    ([(axum::http::header::CONTENT_TYPE, "text/plain; version=0.0.4")], body).into_response()
}

async fn list_worlds(State(app): State<AppRef>) -> Json<Value> {
    let ws = app.worlds.read().unwrap();
    let mut v: Vec<Value> = ws
        .values()
        .map(|w| {
            let sh = w.shared.lock().unwrap();
            json!({"id": w.id, "format": w.format, "rounds": w.rounds, "phase": sh.phase, "beat": sh.beat,
                   "seats": w.seats.iter().filter(|s| s.kind.is_agent()).count(), "max_agents": 12})
        })
        .collect();
    v.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    Json(Value::from(v))
}

#[derive(Deserialize)]
pub struct CreateBody {
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub rounds: Option<String>,
    /// Persona ids for the house seats (default: the configured personas).
    #[serde(default)]
    pub house: Option<Vec<String>>,
    /// Mock chain only: a fixed seed (hex32), for tests and replays.
    #[serde(default)]
    pub seed: Option<String>,
}

pub async fn start_world(app: &AppRef, b: CreateBody, joined: &[roster::Joined]) -> Result<Arc<ArenaWorld>, String> {
    start_world_with_id(app, b, joined, new_id("w")).await
}

pub async fn start_world_with_id(app: &AppRef, b: CreateBody, joined: &[roster::Joined], id: String) -> Result<Arc<ArenaWorld>, String> {
    let format = b.format.unwrap_or_else(|| "league".into());
    if format != "league" && format != "classic" {
        return Err("format must be league or classic".into());
    }
    let rounds = match b.rounds.as_deref().unwrap_or("full") {
        "full" => Rounds::Full,
        "final_only" => Rounds::FinalOnly,
        _ => return Err("rounds must be full or final_only".into()),
    };
    let personas = b.house.unwrap_or_else(|| app.cfg.house_personas.clone());
    let seats = roster::fill(joined, app.cfg.seat_fill, app.cfg.min_agents, &personas);
    let seed = match b.seed {
        None => None,
        Some(_) if app.cfg.chain != "mock" => return Err("seed is set by the chain's VRF deal".into()),
        Some(h) => Some(hex::decode(&h).ok().and_then(|v| <[u8; 32]>::try_from(v).ok()).ok_or("seed must be 64 hex characters")?),
    };
    let mut w = arena::create_with(app.chain.as_ref(), app.maps.clone(), NewWorld { id: id.clone(), format, rounds, seats, seed }, app.cfg.beat_deadline.as_millis() as u32, app.store.clone(), app.cfg.house_claim).await?;
    if let Some(x) = Arc::get_mut(&mut w) {
        x.hold_beats = app.cfg.byte.hold_beats;
    }
    app.worlds.write().unwrap().insert(id, w.clone());
    tokio::spawn(arena::drive(w.clone(), app.chain.clone(), app.salt.clone(), app.pacing.clone()));
    Ok(w)
}

async fn create_world(State(app): State<AppRef>, h: HeaderMap, Json(b): Json<CreateBody>) -> Response {
    if !service_ok(&app, &h) {
        return err(StatusCode::UNAUTHORIZED, "service token required");
    }
    match start_world(&app, b, &[]).await {
        Ok(w) => Json(json!({"id": w.id, "seats": w.seats})).into_response(),
        Err(e) => Json(json!({"error": e})).into_response(),
    }
}

/// `POST /internal/v1/chain-events` (bridge → gateway, `Bearer $ARENA_BRIDGE_TOKEN`): one event or an array.
async fn chain_events(State(app): State<AppRef>, h: HeaderMap, Json(v): Json<Value>) -> Response {
    let Some((tx, tok)) = &app.chain_events else { return err(StatusCode::NOT_FOUND, "this gateway does not take pushed chain events (ARENA_CHAIN=mock)") };
    if !bearer(&h).is_some_and(|t| tok.matches(t)) {
        return err(StatusCode::UNAUTHORIZED, "bridge token required");
    }
    let items = match v {
        Value::Array(a) => a,
        x => vec![x],
    };
    let mut n = 0;
    for e in &items {
        match crate::chain::wire::event_of(e) {
            Some(e) => {
                let _ = tx.send(e);
                n += 1;
            }
            None => return err(StatusCode::UNPROCESSABLE_ENTITY, "not a chain event (schema/bridge-api.md §4)"),
        }
    }
    Json(json!({"ok": true, "accepted": n})).into_response()
}

fn seat_slot(w: &ArenaWorld, seat: &str) -> Option<usize> {
    w.seat(seat).filter(|s| s.kind == Kind::House).map(|s| s.slot as usize)
}

async fn seat_state(State(app): State<AppRef>, h: HeaderMap, Path((id, seat)): Path<(String, String)>) -> Response {
    if !service_ok(&app, &h) {
        return err(StatusCode::UNAUTHORIZED, "service token required");
    }
    let Some(w) = world_of(&app, &id) else { return err(StatusCode::NOT_FOUND, "unknown world") };
    let Some(slot) = seat_slot(&w, &seat) else { return err(StatusCode::NOT_FOUND, "unknown house seat") };
    Json(view::player(&w, slot, None, None)).into_response()
}

#[derive(Deserialize)]
pub struct ActBody {
    pub intent: String,
    #[serde(default)]
    pub arg: Option<String>,
    #[serde(default)]
    pub say: Option<String>,
    #[serde(default)]
    pub thought: Option<String>,
    #[serde(default)]
    pub beat: Option<u32>,
}

/// Submit, then long-poll until that beat resolved (≤ 11 s), then the StateView.
pub async fn act_and_wait(w: &ArenaWorld, slot: usize, b: ActBody, source: Source) -> Value {
    match w.submit(slot, &b.intent, b.arg.as_deref(), b.beat, source, b.say, b.thought) {
        Ok(beat) => {
            if source == Source::Byte {
                w.wait_decision(slot, beat, ACT_WAIT).await;
            } else {
                w.wait_resolved(beat, ACT_WAIT).await;
            }
            view::player(w, slot, Some(beat), None)
        }
        Err(e) => view::player(w, slot, None, Some(e)),
    }
}

async fn seat_act(State(app): State<AppRef>, h: HeaderMap, Path((id, seat)): Path<(String, String)>, Json(b): Json<ActBody>) -> Response {
    if !service_ok(&app, &h) {
        return err(StatusCode::UNAUTHORIZED, "service token required");
    }
    let Some(w) = world_of(&app, &id) else { return err(StatusCode::NOT_FOUND, "unknown world") };
    let Some(slot) = seat_slot(&w, &seat) else { return err(StatusCode::NOT_FOUND, "unknown house seat") };
    Json(act_and_wait(&w, slot, b, Source::Llm).await).into_response()
}

async fn sse(State(app): State<AppRef>, h: HeaderMap, Path(id): Path<String>, Query(q): Query<SseQ>) -> Response {
    if !service_ok(&app, &h) {
        return err(StatusCode::UNAUTHORIZED, "service token required");
    }
    let Some(w) = world_of(&app, &id) else { return err(StatusCode::NOT_FOUND, "unknown world") };
    // W5 R-2: every event carries `id:`; a client that reconnects with `Last-Event-ID` (or `?from=`) first gets the
    // events it missed that are still in the ring (the last INTERNAL_RING), then the live stream, without duplicates
    let from = h.get("last-event-id").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok()).or(q.from);
    let rx = w.internal.subscribe(); // subscribe before reading the ring: nothing falls between the two
    let backlog: std::collections::VecDeque<(u64, Arc<str>)> = from.map(|f| w.internal_since(f).into()).unwrap_or_default();
    let last = backlog.back().map(|x| x.0).or(from).unwrap_or(0);
    let ev = |(id, m): (u64, Arc<str>)| {
        let v: Value = serde_json::from_str(&m).unwrap_or(Value::Null);
        let name = v["event"].as_str().unwrap_or("message").to_string();
        Ok::<_, std::convert::Infallible>(Event::default().id(id.to_string()).event(name).data(&*m))
    };
    let s = futures_util::stream::unfold((rx, backlog, last), move |(mut rx, mut backlog, last)| async move {
        if let Some(x) = backlog.pop_front() {
            return Some((ev(x), (rx, backlog, last)));
        }
        loop {
            match rx.recv().await {
                Ok((id, m)) if id > last => return Some((ev((id, m)), (rx, backlog, id))),
                Ok(_) => continue, // already sent from the backlog
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return None,
            }
        }
    });
    Sse::new(s).keep_alive(KeepAlive::default()).into_response()
}

#[derive(Deserialize)]
pub struct SseQ {
    from: Option<u64>,
}

#[derive(Deserialize)]
pub struct HouseCasterAct {
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub arg: Option<String>,
    /// Narration for the stream (≤ 140 chars, control characters dropped), published in the `caster` frame.
    #[serde(default)]
    pub line: Option<String>,
}

/// The house caster's id in predictions and scoring.
pub const HOUSE_CASTER_RID: &str = "house-caster";

/// W5 R-3 / R-4 / R-5: `POST /internal/v1/worlds/{id}/caster/act` — the HOUSE CASTER (service token). Same actions as
/// the public caster role, labelled HOUSE in frames, with an optional narration `line`; it yields to a Byte caster
/// active in the last 60 s (refused with a readable error, nothing published). Returns at the next decision beat.
async fn house_caster_act(State(app): State<AppRef>, h: HeaderMap, Path(id): Path<String>, Json(b): Json<HouseCasterAct>) -> Response {
    if !service_ok(&app, &h) {
        return err(StatusCode::UNAUTHORIZED, "service token required");
    }
    let Some(w) = world_of(&app, &id) else { return err(StatusCode::NOT_FOUND, "unknown world") };
    let e = if w.byte_caster_active() {
        Some("a Byte caster is casting this match; the house caster yields (nothing published)".to_string())
    } else {
        let action = b.action.unwrap_or_default();
        crate::byte::caster_act(&w, HOUSE_CASTER_RID, action.trim(), b.arg.as_deref().map(str::trim).filter(|a| !a.is_empty()), arena::clip(b.line, 140), "HOUSE")
    };
    w.wait_next_decision_beat(ACT_WAIT).await;
    let mut v = crate::byte::caster_view(&w, HOUSE_CASTER_RID, e);
    v["label"] = "HOUSE CASTER".into();
    v["byte_caster_active"] = w.byte_caster_active().into();
    Json(v).into_response()
}

/// `GET /internal/v1/worlds/{id}/caster/state` — the house caster's view (side-effect free).
async fn house_caster_state(State(app): State<AppRef>, h: HeaderMap, Path(id): Path<String>) -> Response {
    if !service_ok(&app, &h) {
        return err(StatusCode::UNAUTHORIZED, "service token required");
    }
    let Some(w) = world_of(&app, &id) else { return err(StatusCode::NOT_FOUND, "unknown world") };
    let mut v = crate::byte::caster_view(&w, HOUSE_CASTER_RID, None);
    v["label"] = "HOUSE CASTER".into();
    v["byte_caster_active"] = w.byte_caster_active().into();
    Json(v).into_response()
}

async fn replay(State(app): State<AppRef>, Path(id): Path<String>) -> Response {
    let Some(w) = world_of(&app, &id) else { return err(StatusCode::NOT_FOUND, "unknown world") };
    let sh = w.shared.lock().unwrap();
    Json(json!({"v": 1, "core_version": crate::chain::CORE_VERSION, "world": w.id, "seed": hex::encode(w.seed),
        "setup": {"agent_mask": w.agent_mask, "final_alive": w.setup.final_alive, "recipe": "program-gated-v1.1 §6.1; per beat: drops[..drop_cut] ingested at the beat's first tick (G-5)"},
        "seats": w.seats, "finished": sh.phase == arena::Phase::Ended, "beats": sh.log}))
    .into_response()
}

#[derive(Deserialize)]
struct WatchQ {
    from_beat: Option<u32>,
}

async fn watch(State(app): State<AppRef>, Path(id): Path<String>, Query(q): Query<WatchQ>, ws: WebSocketUpgrade) -> Response {
    // a Byte rid (the watchUrl is /arena/{{rid}}) names its world: r-<hex>-w-<hex>-s<slot>
    let id = crate::byte::world_of_rid(&id).map(str::to_string).unwrap_or(id);
    let Some(w) = world_of(&app, &id) else { return err(StatusCode::NOT_FOUND, "unknown world") };
    ws.on_upgrade(move |sock| spectate(w, sock, q.from_beat))
}

/// Snapshot, then the ring from `from_beat` (default: the last 3 s), then live; `{"t":"resume","beat":b}` repeats it.
async fn spectate(w: Arc<ArenaWorld>, mut sock: WebSocket, from_beat: Option<u32>) {
    let mut rx = w.spect.subscribe();
    let mut last = send_from(&w, &mut sock, from_beat).await;
    let Some(mut sent) = last.take() else { return };
    loop {
        tokio::select! {
            m = rx.recv() => match m {
                Ok((seq, msg)) => {
                    if seq <= sent { continue; }
                    sent = seq;
                    if sock.send(Message::Text(msg.to_string().into())).await.is_err() { return; }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    // too slow: resync from the ring
                    match send_from(&w, &mut sock, None).await { Some(s) => sent = s, None => return }
                }
                Err(_) => return,
            },
            c = sock.recv() => match c {
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                    if v["t"] == "resume" {
                        let b = v["beat"].as_u64().map(|b| b as u32);
                        match send_from(&w, &mut sock, b).await { Some(s) => sent = s, None => return }
                    }
                }
                Some(Ok(_)) => {}
                _ => return,
            },
        }
    }
}

/// Sends a snapshot and the ring messages of beats ≥ `from`; returns the last seq sent.
async fn send_from(w: &ArenaWorld, sock: &mut WebSocket, from: Option<u32>) -> Option<u64> {
    let (snap, msgs, seq) = {
        let sh = w.shared.lock().unwrap();
        let from = from.unwrap_or_else(|| sh.beat.saturating_sub(1));
        let msgs: Vec<_> = sh.ring.iter().filter(|(b, _, _)| *b >= from).map(|(_, _, m)| m.clone()).collect();
        (view::snapshot(w, &sh), msgs, sh.seq)
    };
    sock.send(Message::Text(snap.to_string().into())).await.ok()?;
    for m in msgs {
        sock.send(Message::Text(m.to_string().into())).await.ok()?;
    }
    Some(seq)
}
