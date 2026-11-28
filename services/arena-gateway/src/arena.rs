//! One match world and its beat driver (doc 04 §3–4, doc 17 §5).
//!
//! The driver task owns the preview [`Sim`]; everything readers need (views, replay, frames) is published into
//! [`Shared`] after each beat, so a slow reader never holds up a beat. The chain is the authority: every beat goes
//! through `beat::run_beat` (commit → reveal → advance → preview → verify against the chain World).

use crate::beat::{check_cv, decision_close, resume_beat, run_beat, validated, BeatError, Verify};
use crate::chain::{ChainBridge, ChainEvent, MatchKeys, MatchSpec};
use crate::commit::SaltKey;
use crate::frames;
use crate::intents;
use crate::roster::{Kind, Seat};
use crate::sim::{MapSet, MatchSetup, Sim};
use rush_core::bots::intent::Intent;
use rush_core::world::{World, MAX_PLAYERS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, watch, Notify};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rounds {
    Full,
    FinalOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Lobby,
    Decide,
    Resolving,
    Ended,
}

/// Where a decision came from (logged per beat, doc 04 §11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Llm,
    Byte,
    Auto,
}

#[derive(Clone, Debug)]
pub struct Submission {
    pub intent: Intent,
    pub source: Source,
    pub say: Option<String>,
    pub thought: Option<String>,
    /// For idempotency: the request as sent (`intent`, `arg`).
    pub key: (String, Option<String>),
    /// Further decision beats this intent is held for (Byte `hold_beats`); re-committed while still valid.
    pub hold: u8,
}

/// One resolved beat: everything `/replay` needs (program-gated.md §6), plus what the chain said.
#[derive(Clone, Debug, Serialize)]
pub struct BeatRecord {
    pub beat: u32,
    pub start_tick: u32,
    pub ticks: u32,
    /// 12 × [code, arg] as the chain applied them (hex in the replay).
    #[serde(serialize_with = "ser_intents")]
    pub intents: [[u8; 2]; MAX_PLAYERS],
    #[serde(serialize_with = "ser_hash")]
    pub hash: u64,
    pub live_mask: u16,
    pub verified: bool,
    /// Chaos Drops (G-5): the beat's cut, and the match's purchases (kinds) known at that beat.
    pub drop_cut: u8,
    #[serde(serialize_with = "ser_hex")]
    pub drops: Vec<u8>,
    /// The World after this beat came from the chain, not from a replay (a P0 reload, or a resync over beats the
    /// gateway did not see): a restart loads these bytes instead of replaying the beat. Not in `/replay`.
    #[serde(skip)]
    pub reload: Option<Vec<u8>>,
}

fn ser_hex<S: serde::Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&hex::encode(v))
}

fn ser_intents<S: serde::Serializer>(v: &[[u8; 2]; MAX_PLAYERS], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&hex::encode(v.concat()))
}
fn ser_hash<S: serde::Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&format!("{v:016x}"))
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct OnchainBeat {
    pub beat: u32,
    pub committed: bool,
    pub revealed: bool,
    pub advanced: bool,
    pub verified: bool,
}

/// Spectator message with its sequence number (resume skips what a client already has).
pub type Msg = (u64, Arc<str>);

pub struct Shared {
    /// The World at the open beat's gate (views read this).
    pub world: World,
    pub phase: Phase,
    /// The beat open for decisions (or resolving).
    pub beat: u32,
    /// Resolved beats so far (`moves`).
    pub moves: u32,
    pub deadline: Option<Instant>,
    pub live: u16,
    pub subs: [Option<Submission>; MAX_PLAYERS],
    /// Arrived while the beat was resolving: applied to the next beat if still valid there.
    pub next_subs: [Option<Submission>; MAX_PLAYERS],
    pub last_applied: [[u8; 2]; MAX_PLAYERS],
    pub log: Vec<BeatRecord>,
    /// The last 10 beats of spectator messages: (beat, seq, msg).
    pub ring: VecDeque<(u32, u64, Arc<str>)>,
    pub seq: u64,
    pub events: VecDeque<String>,
    pub radio: VecDeque<(String, String)>,
    pub thoughts: Vec<(u8, String)>,
    pub onchain: Option<OnchainBeat>,
    pub last_tx: Option<String>,
    pub p0: u32,
    pub stalled: Option<String>,
    /// The chain aborted the match (`Aborted` event, or the chain refused decisions with an abort).
    pub aborted: bool,
    pub champion: Option<u8>,
    pub settled: bool,
    /// When the director reached DONE (a run finishes on the chain's settle, or `FINISH_WITHOUT_SETTLE` later).
    pub ended_at: Option<Instant>,
    /// Highlight candidates for the caster and the spectator (last 20).
    pub highlights: VecDeque<Highlight>,
    pub hl_seq: u32,
    /// Eliminations in order: (beat, slot).
    pub eliminations: Vec<(u32, u8)>,
    /// Caster predictions (sealed: views show only their kind until they resolve).
    pub predictions: Vec<Prediction>,
    /// W5 R-2: the last internal (house-runner) events with their ids, for SSE resume (`Last-Event-ID` / `?from=`).
    pub internal_ring: VecDeque<(u64, Arc<str>)>,
    pub internal_seq: u64,
    /// W5 R-2: the round of the last opened beat (a `phase: round` event when it changes).
    pub last_round: u8,
    /// W5 R-3: when a Byte (public) caster last acted or read state; the house caster yields while it is recent.
    pub byte_caster_at: Option<Instant>,
    /// frames.md v1.1: markets and Chaos Drop purchases for the `market` / `chaos` messages and the caster view.
    pub spect: crate::spectate::SpectState,
}

/// Internal events kept for SSE resume.
pub const INTERNAL_RING: usize = 256;
/// W5 R-3: the house caster yields while a Byte caster was active this recently.
pub const BYTE_CASTER_PRIORITY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Serialize)]
pub struct Highlight {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub actors: Vec<String>,
    pub drama: f32,
    pub beat: u32,
}

#[derive(Clone, Debug)]
pub struct Prediction {
    pub rid: String,
    /// `predict_winner` | `predict_next_out`
    pub kind: &'static str,
    pub target: u8,
    pub beat: u32,
    pub round: u8,
    /// For `predict_next_out`: eliminations already known when it was made.
    pub elims_before: usize,
}

/// A run finishes when the chain settled the match, or this long after DONE if no settle arrived (chain lag).
pub const FINISH_WITHOUT_SETTLE: Duration = Duration::from_secs(120);

impl Shared {
    /// `status: finished` for runs: the match ended and the chain settled it (or the settle is overdue).
    pub fn finished(&self) -> bool {
        self.phase == Phase::Ended && (self.settled || self.aborted || self.ended_at.is_some_and(|t| t.elapsed() >= FINISH_WITHOUT_SETTLE))
    }

    /// A caster's score: winner calls 10 + up to 40 for calling it early (−1 per 4 beats), next-out calls 10 each.
    pub fn caster_score(&self, rid: &str) -> (i64, bool) {
        let mut score = 0i64;
        let mut called = false;
        for p in self.predictions.iter().filter(|p| p.rid == rid) {
            match p.kind {
                "predict_winner" if self.champion == Some(p.target) => {
                    score += 10 + (40 - p.beat as i64 / 4).max(0);
                    called |= p.round < 4;
                }
                "predict_next_out" if self.eliminations.get(p.elims_before).is_some_and(|e| e.1 == p.target) => score += 10,
                _ => {}
            }
        }
        (score, called)
    }
}

pub struct ArenaWorld {
    pub id: String,
    pub format: String,
    pub rounds: Rounds,
    pub seats: Vec<Seat>,
    pub agent_mask: u16,
    pub m: MatchKeys,
    pub seed: [u8; 32],
    pub setup: MatchSetup,
    pub maps: Arc<MapSet>,
    pub shared: Mutex<Shared>,
    pub spect: broadcast::Sender<Msg>,
    /// Internal events (house runners' SSE): (id, JSON). Ids are per world and increase by 1 (resume, W5 R-2).
    pub internal: broadcast::Sender<(u64, Arc<str>)>,
    pub resolved: watch::Sender<u32>,
    /// Beats opened so far (beat + 1 after each open).
    pub opened: watch::Sender<u32>,
    pub wake: Notify,
    pub created: Instant,
    pub store: Option<crate::store::Store>,
    /// Byte seats' hold (config `ARENA_BYTE_HOLD_BEATS`).
    pub hold_beats: u8,
    /// Set once the chain aborted the match (the driver stops).
    pub aborted: watch::Sender<bool>,
}

pub const RING_BEATS: u32 = 10;

impl ArenaWorld {
    pub fn seat(&self, id: &str) -> Option<&Seat> {
        self.seats.iter().find(|s| s.id == id)
    }
    pub fn seat_id(&self, slot: usize) -> String {
        self.seats.get(slot).map_or_else(|| format!("slot-{slot}"), |s| s.id.clone())
    }

    /// Sends a spectator message (kept in the ring for resume).
    pub fn publish(&self, beat: u32, v: &Value) {
        let msg: Arc<str> = Arc::from(v.to_string());
        let mut sh = self.shared.lock().unwrap();
        sh.seq += 1;
        let seq = sh.seq;
        sh.ring.push_back((beat, seq, msg.clone()));
        while sh.ring.front().is_some_and(|(b, _, _)| b + RING_BEATS <= beat) {
            sh.ring.pop_front();
        }
        let _ = self.spect.send((seq, msg));
    }

    fn internal_event(&self, v: Value) {
        let msg: Arc<str> = Arc::from(v.to_string());
        let id = {
            let mut sh = self.shared.lock().unwrap();
            sh.internal_seq += 1;
            let id = sh.internal_seq;
            sh.internal_ring.push_back((id, msg.clone()));
            while sh.internal_ring.len() > INTERNAL_RING {
                sh.internal_ring.pop_front();
            }
            id
        };
        let _ = self.internal.send((id, msg));
    }

    /// Internal events after `from` still in the ring (SSE resume), oldest first.
    pub fn internal_since(&self, from: u64) -> Vec<(u64, Arc<str>)> {
        let sh = self.shared.lock().unwrap();
        sh.internal_ring.iter().filter(|(id, _)| *id > from).cloned().collect()
    }

    /// W5 R-3: is a Byte caster casting (active within [`BYTE_CASTER_PRIORITY`])?
    pub fn byte_caster_active(&self) -> bool {
        self.shared.lock().unwrap().byte_caster_at.is_some_and(|t| t.elapsed() < BYTE_CASTER_PRIORITY)
    }

    /// The text form of an intent record for this world's seat ids.
    pub fn render(&self, rec: [u8; 2]) -> String {
        intents::render(Intent::from_bytes(rec), |s| self.seat_id(s))
    }

    /// Submit an intent for `slot` (internal house seats and the Byte contract). Returns the beat it applies to.
    /// `beat`: if the caller names a beat that already closed, a readable refusal (doc 04 §4).
    #[allow(clippy::too_many_arguments)]
    pub fn submit(&self, slot: usize, name: &str, arg: Option<&str>, beat: Option<u32>, source: Source, say: Option<String>, thought: Option<String>) -> Result<u32, String> {
        let mut sh = self.shared.lock().unwrap();
        if sh.phase == Phase::Ended {
            return Err("the match is over; no more moves".into());
        }
        if sh.world.dir.alive >> slot & 1 == 0 && sh.world.dir.roster >> slot & 1 == 1 {
            return Err("you are out of the match; you can keep watching (phase spectating)".into());
        }
        if let Some(b) = beat {
            if b < sh.beat || (b == sh.beat && sh.phase == Phase::Resolving) {
                let now = if sh.phase == Phase::Resolving { sh.beat + 1 } else { sh.beat };
                return Err(format!("beat {b} already closed; now deciding beat {now}"));
            }
        }
        let alive: Vec<String> = (0..MAX_PLAYERS).filter(|&s| s != slot && sh.world.dir.alive >> s & 1 == 1).map(|s| self.seat_id(s)).collect();
        let i = intents::parse(&sh.world, slot, name, arg, |id| self.seat(id).map(|s| s.slot as usize), &alive)?;
        let key = (name.trim().to_string(), arg.map(|a| a.trim().to_string()).filter(|a| !a.is_empty() && a != "{{arg}}"));
        let source = if i.is_auto() { Source::Auto } else { source };
        let sub = Submission { intent: i, source, say: clip(say, 120), thought: clip(thought, 160), key, hold: if source == Source::Byte { self.hold_beats.saturating_sub(1) } else { 0 } };
        if sh.phase == Phase::Decide && sh.live >> slot & 1 == 1 {
            // idempotent: the same act during the same open beat changes nothing
            sh.subs[slot] = Some(sub);
            let b = sh.beat;
            drop(sh);
            self.wake.notify_one();
            Ok(b)
        } else {
            let b = sh.beat + 1;
            sh.next_subs[slot] = Some(sub);
            Ok(b)
        }
    }

    /// Waits until `beat` resolved and then until `slot`'s next decision opens (or it is out, or the match ended), at
    /// most `max`: one call per decision, with no polling through beats without decisions (Byte's call budget).
    pub async fn wait_decision(&self, slot: usize, beat: u32, max: Duration) {
        let until = tokio::time::Instant::now() + max;
        let mut rx = self.resolved.subscribe();
        let mut op = self.opened.subscribe();
        let _ = tokio::time::timeout_at(until, rx.wait_for(|m| *m > beat)).await;
        loop {
            {
                let sh = self.shared.lock().unwrap();
                let held = sh.subs[slot].as_ref().is_some_and(|x| x.hold > 0) || sh.next_subs[slot].as_ref().is_some_and(|x| x.hold > 0);
                if sh.phase == Phase::Ended || sh.world.dir.alive >> slot & 1 == 0 || (sh.phase == Phase::Decide && sh.live >> slot & 1 == 1 && sh.subs[slot].is_none() && !held) {
                    return;
                }
            }
            let woke = tokio::time::timeout_at(until, async {
                tokio::select! {
                    r = rx.changed() => r.is_ok(),
                    r = op.changed() => r.is_ok(),
                }
            })
            .await;
            if !matches!(woke, Ok(true)) {
                return;
            }
        }
    }

    /// Waits `max`, or less if the match ends (a spectator's `watch`: ≤ 6 calls a minute however short beats are).
    pub async fn wait_watch(&self, max: Duration) {
        let mut rx = self.resolved.subscribe();
        let until = tokio::time::Instant::now() + max;
        loop {
            if self.shared.lock().unwrap().phase == Phase::Ended {
                return;
            }
            if !matches!(tokio::time::timeout_at(until, rx.changed()).await, Ok(Ok(()))) {
                return;
            }
        }
    }

    /// Waits for the next beat with decisions to open (or the match to end), at most `max` (the caster's pace).
    pub async fn wait_next_decision_beat(&self, max: Duration) {
        let until = tokio::time::Instant::now() + max;
        let mut op = self.opened.subscribe();
        let start = *op.borrow();
        loop {
            {
                let sh = self.shared.lock().unwrap();
                if sh.phase == Phase::Ended || (*op.borrow() > start && sh.phase == Phase::Decide) {
                    return;
                }
            }
            if !matches!(tokio::time::timeout_at(until, op.changed()).await, Ok(Ok(()))) {
                return;
            }
        }
    }

    /// Waits until `beat` resolved (or the match ended), at most `max`.
    pub async fn wait_resolved(&self, beat: u32, max: Duration) {
        let mut rx = self.resolved.subscribe();
        let _ = tokio::time::timeout(max, rx.wait_for(|m| *m > beat)).await;
    }
}

pub fn clip(s: Option<String>, n: usize) -> Option<String> {
    s.map(|t| t.chars().filter(|c| !c.is_control()).take(n).collect::<String>()).filter(|t| !t.trim().is_empty())
}

/// How the driver paces beats.
#[derive(Clone, Debug)]
pub struct Pacing {
    pub deadline: Duration,
    /// Wall-clock pacing so the stream plays in real time: a beat without decisions waits for the previous beats'
    /// playback; a decision beat closes no earlier than the end of the previous playback. Off in tests.
    pub realtime: bool,
    /// Review G4: the local window closes this long before the chain's `beat_deadline_slot` (time for the commits to
    /// land).
    pub margin: Duration,
    /// Review G2: attempts per beat (each bounded by the bridge client's timeouts) before the driver gives the match
    /// up as stuck (alert `beat_stuck`; the bridge's stuck verdict aborts it, A4 §4).
    pub max_attempts: u32,
}

impl Pacing {
    pub fn new(deadline: Duration, realtime: bool) -> Pacing {
        Pacing { deadline, realtime, margin: Duration::from_millis(1_500), max_attempts: 8 }
    }
}

pub struct NewWorld {
    pub id: String,
    pub format: String,
    pub rounds: Rounds,
    pub seats: Vec<Seat>,
    pub seed: Option<[u8; 32]>,
}

/// Creates the match on the chain and the world; does not start the driver. House seats join without a claim key.
pub async fn create(chain: &dyn ChainBridge, maps: Arc<MapSet>, n: NewWorld, window_ms: u32, store: Option<crate::store::Store>) -> Result<Arc<ArenaWorld>, String> {
    create_with(chain, maps, n, window_ms, store, None).await
}

/// The per-seat specs the bridge joins with (bridge-api v1.2 §2.0): every agent seat its callsign (the seat id, when
/// it fits the rule); `Kind::House` seats also `house_claim` (FIN-01), other agents none yet (their own key: W3c /
/// model D). A claim key always comes with a callsign (`join_agent` refuses a wallet with a zero callsign).
pub fn seat_specs(seats: &[crate::roster::Seat], agent_mask: u16, house_claim: Option<[u8; 32]>) -> Vec<crate::chain::SeatSpec> {
    seats
        .iter()
        .filter(|x| agent_mask >> x.slot & 1 == 1)
        .map(|x| {
            let callsign = crate::chain::callsign_ok(&x.id).then(|| x.id.clone());
            let claim_key = if x.kind == crate::roster::Kind::House && house_claim.is_some() {
                if callsign.is_none() {
                    // the program refuses a claim key with a zero callsign: this house seat's Crown stays NO_CROWN
                    eprintln!("{}", serde_json::json!({"level": "warn", "what": "house_seat_without_callsign", "seat": x.id, "detail": "no claim key: a callsign is 1-32 of [A-Za-z0-9_-]"}));
                }
                callsign.as_ref().and(house_claim)
            } else {
                None
            };
            crate::chain::SeatSpec { slot: x.slot, claim_key, callsign }
        })
        .collect()
}

/// `create` with the house seats' claim key (FIN-01).
pub async fn create_with(chain: &dyn ChainBridge, maps: Arc<MapSet>, n: NewWorld, window_ms: u32, store: Option<crate::store::Store>, house_claim: Option<[u8; 32]>) -> Result<Arc<ArenaWorld>, String> {
    let agent_mask = crate::roster::agent_mask(&n.seats);
    let final_alive = match n.rounds {
        Rounds::Full => None,
        // the Final takes 3: the first three agent seats
        Rounds::FinalOnly => Some((0..MAX_PLAYERS).filter(|s| agent_mask >> s & 1 == 1).take(3).fold(0u16, |m, s| m | 1 << s)),
    };
    let agent_mask = final_alive.unwrap_or(agent_mask);
    let seat_specs = seat_specs(&n.seats, agent_mask, house_claim);
    let spec = MatchSpec { agent_mask, window_ms, seed: n.seed, final_alive, seats: seat_specs };
    let mut rx = chain.subscribe();
    let m = chain.create_match(&spec).await.map_err(|e| format!("create_match failed: {e}"))?;
    // the seed: the chain's VRF deal (the mock reports it in GatedStart)
    let seed = loop {
        match tokio::time::timeout(Duration::from_secs(30), rx.recv()).await {
            Ok(Ok(ChainEvent::GatedStart { m: k, seed, core_version, .. })) if k == m => {
                // G5: refuse another core version before anything is previewed
                if core_version != crate::chain::CORE_VERSION {
                    return Err(format!("the chain runs core version {core_version}, the gateway {}", crate::chain::CORE_VERSION));
                }
                break seed;
            }
            Ok(Ok(_)) => continue,
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
            _ => match n.seed {
                Some(s) => {
                    // no GatedStart in time: G5 from the World itself before anything is previewed
                    let cw = chain.read_world(&m).await.map_err(|e| format!("create: chain read failed: {e}"))?;
                    check_cv(&cw).map_err(|e| format!("the chain runs core version {} ({e:?})", cw.core_version))?;
                    break s;
                }
                None => return Err("no GatedStart from the chain".into()),
            },
        }
    };
    let setup = MatchSetup { seed, agent_mask, final_alive };
    let sim = Sim::new_match(maps.clone(), setup);
    // in final_only, seats outside the Final are labelled as out bots
    let mut seats = n.seats;
    if let Some(alive) = final_alive {
        for s in seats.iter_mut() {
            if alive >> s.slot & 1 == 0 && s.kind != Kind::Bot {
                *s = Seat { slot: s.slot, id: format!("bot-{}", s.slot), name: format!("Bot {}", s.slot), kind: Kind::Bot };
            }
        }
    }
    let w = assemble(n.id, n.format, n.rounds, seats, m, setup, maps, store, sim.w);
    if let Some(st) = &w.store {
        st.save_header(&w.header()).map_err(|e| format!("saving the world header failed: {e}"))?;
    }
    Ok(w)
}

#[allow(clippy::too_many_arguments)]
fn assemble(id: String, format: String, rounds: Rounds, seats: Vec<Seat>, m: MatchKeys, setup: MatchSetup, maps: Arc<MapSet>, store: Option<crate::store::Store>, world: World) -> Arc<ArenaWorld> {
    let (spect, _) = broadcast::channel(4096);
    let (internal, _) = broadcast::channel(256);
    let (resolved, _) = watch::channel(0);
    let (opened, _) = watch::channel(0);
    let shared = Shared {
        world,
        phase: Phase::Lobby,
        beat: 0,
        moves: 0,
        deadline: None,
        live: 0,
        subs: Default::default(),
        next_subs: Default::default(),
        last_applied: [Intent::AUTO.to_bytes(); MAX_PLAYERS],
        log: Vec::new(),
        ring: VecDeque::new(),
        seq: 0,
        events: VecDeque::new(),
        radio: VecDeque::new(),
        thoughts: Vec::new(),
        onchain: None,
        last_tx: None,
        p0: 0,
        stalled: None,
        aborted: false,
        champion: None,
        internal_ring: VecDeque::new(),
        internal_seq: 0,
        last_round: 0,
        byte_caster_at: None,
        settled: false,
        ended_at: None,
        highlights: VecDeque::new(),
        hl_seq: 0,
        eliminations: Vec::new(),
        predictions: Vec::new(),
        spect: Default::default(),
    };
    Arc::new(ArenaWorld { id, format, rounds, seats, agent_mask: setup.agent_mask, m, seed: setup.seed, setup, maps, shared: Mutex::new(shared), spect, internal, resolved, opened, wake: Notify::new(), created: Instant::now(), store, hold_beats: 1, aborted: watch::channel(false).0 })
}

impl ArenaWorld {
    pub fn header(&self) -> crate::store::Header {
        crate::store::Header {
            v: 1,
            id: self.id.clone(),
            format: self.format.clone(),
            rounds: self.rounds,
            seats: self.seats.clone(),
            seed: hex::encode(self.seed),
            agent_mask: self.agent_mask,
            final_alive: self.setup.final_alive,
            arena: hex::encode(self.m.arena),
            match_: hex::encode(self.m.match_),
        }
    }
}

/// Where a driver starts: beat 0 of a new match, or the beat after the last saved one.
pub struct Start {
    pub sim: Sim,
    pub beat: u32,
    pub elig: u16,
    /// The chain's close of this beat's decision window (G4), when known.
    pub close: Option<Instant>,
    /// H1: the intents this beat already committed before a restart (from the store's write-ahead record): the beat
    /// re-uses them instead of opening a new decision window.
    pub preset: Option<[Intent; MAX_PLAYERS]>,
}

/// Rebuilds a world from its saved header and beat log: replays every saved beat (the hashes must match the log),
/// then reconciles with the chain, the authority: if the chain already ran a beat the log lacks (a crash after
/// `advance`), that beat is replayed with the chain's `cur_intents` and checked at its gate; if the chain World
/// differs, the chain wins (P0). Returns the world and where its driver resumes.
pub async fn restore(chain: &dyn ChainBridge, maps: Arc<MapSet>, h: crate::store::Header, log: Vec<BeatRecord>, store: crate::store::Store) -> Result<(Arc<ArenaWorld>, Start), String> {
    let hx = |s: &str| -> Result<[u8; 32], String> { hex::decode(s).ok().and_then(|v| v.try_into().ok()).ok_or_else(|| format!("world {}: bad key in header", h.id)) };
    let m = MatchKeys { arena: hx(&h.arena)?, match_: hx(&h.match_)? };
    let setup = MatchSetup { seed: hx(&h.seed)?, agent_mask: h.agent_mask, final_alive: h.final_alive };
    let mut sim = Sim::new_match(maps.clone(), setup);
    for r in &log {
        if let Some(b) = &r.reload {
            // the World after this beat came from the chain (P0 reload or resync): load it, nothing to replay
            sim.drops = r.drops.clone();
            sim.drop_cut = r.drop_cut as usize;
            sim.records = r.intents;
            if !sim.reload(b) || sim.hash() != r.hash {
                return Err(format!("world {}: saved chain World of beat {} does not load", h.id, r.beat));
            }
            continue;
        }
        if sim.w.tick != r.start_tick {
            return Err(format!("world {}: beat {} starts at tick {} in the log, {} in the replay", h.id, r.beat, r.start_tick, sim.w.tick));
        }
        sim.drops = r.drops.clone();
        sim.drop_cut = r.drop_cut as usize;
        sim.set_records(r.intents);
        sim.run_beat(|_, _| {});
        if sim.hash() != r.hash {
            return Err(format!("world {}: replay of beat {} does not reach the saved hash", h.id, r.beat));
        }
    }
    let w = assemble(h.id.clone(), h.format.clone(), h.rounds, h.seats.clone(), m, setup, maps, Some(store), sim.w);
    let mut beat = log.len() as u32;
    {
        let mut sh = w.shared.lock().unwrap();
        sh.moves = beat;
        if let Some(l) = log.last() {
            sh.last_applied = l.intents;
        }
        sh.log = log;
    }
    w.resolved.send_replace(beat);
    let cw = chain.read_world(&m).await.map_err(|e| format!("world {}: chain read failed: {e}", h.id))?;
    // G5: refuse another core version before replaying anything against the chain
    check_cv(&cw).map_err(|e| format!("world {}: {e:?}", h.id))?;
    // H1: the intents of the open beat, if they were written ahead of its commits before the restart
    let preset = store_pending(&w, beat);
    let ahead = match cw.beat == beat + 1 {
        true => match gate_with_drops(chain, &m, beat).await {
            Ok(g) => Some(g),
            Err(crate::chain::ChainError::Ahead { .. }) => None,
            Err(e) => return Err(format!("world {}: gate of beat {beat}: {e}", h.id)),
        },
        false => None,
    };
    if cw.beat > beat + 1 || (cw.beat == beat + 1 && ahead.is_none()) {
        // the chain ran beats the log lacks and their intents are gone from the account: take the chain World
        let mut sim = sim;
        let (recs, g) = resync(chain, &w.id, &m, &mut sim, beat).await?;
        let close = g.window_left().map(|d| Instant::now() + d);
        let mut sh = w.shared.lock().unwrap();
        for rec in recs {
            if let Some(st) = &w.store {
                st.append(&w.id, &rec).map_err(|e| e.to_string())?;
            }
            sh.log.push(rec);
            sh.moves += 1;
        }
        sh.last_applied = g.cur_intents;
        sh.world = sim.w;
        drop(sh);
        w.resolved.send_replace(g.beat);
        return Ok((w, Start { sim, beat: g.beat, elig: g.elig_mask, close, preset: None }));
    }
    if let Some(g) = ahead {
        // the chain advanced a beat we never logged: replay it with what the chain applied
        let start_tick = sim.w.tick;
        sim.drops = g.drops.clone();
        sim.drop_cut = g.drop_cut as usize;
        sim.set_records(g.cur_intents);
        let ticks = sim.run_beat(|_, _| {});
        // G5: raw bytes
        let verified = g.bytes == sim.to_bytes() && g.gate_tick == sim.w.tick;
        if !verified {
            alert(&h.id, "P0_chain_mismatch", json!({"beat": beat, "on": "restore"}));
            sim.records = g.cur_intents;
            if !sim.reload(&g.bytes) {
                return Err(format!("world {}: the chain World of beat {beat} does not load", h.id));
            }
            w.shared.lock().unwrap().p0 += 1;
        }
        let rec = BeatRecord { beat, start_tick, ticks, intents: g.cur_intents, hash: sim.hash(), live_mask: g.live_mask, verified, drop_cut: g.drop_cut, drops: g.drops.clone(), reload: (!verified).then(|| g.bytes.clone()) };
        let close = g.window_left().map(|d| Instant::now() + d);
        if let Some(st) = &w.store {
            st.append(&w.id, &rec).map_err(|e| e.to_string())?;
        }
        let mut sh = w.shared.lock().unwrap();
        sh.log.push(rec);
        sh.last_applied = g.cur_intents;
        sh.moves += 1;
        sh.world = sim.w;
        beat += 1;
        drop(sh);
        w.resolved.send_replace(beat);
        return Ok((w, Start { sim, beat, elig: g.elig_mask, close, preset: None }));
    }
    if cw.beat != beat || !cw.gate_reached {
        return Err(format!("world {}: the chain is at beat {} (gate {}), the log at {beat}", h.id, cw.beat, cw.gate_reached));
    }
    if cw.bytes != sim.to_bytes() {
        alert(&h.id, "P0_chain_mismatch", json!({"beat": beat, "on": "restore"}));
        sim.records = cw.cur_intents;
        if !sim.reload(&cw.bytes) {
            return Err(format!("world {}: the chain World does not load", h.id));
        }
        let mut sh = w.shared.lock().unwrap();
        sh.world = sim.w;
        sh.p0 += 1;
        // record it: the last beat's record is amended with the chain World, so the next restart loads it
        if let Some(last) = sh.log.last().cloned() {
            let amended = BeatRecord { hash: sim.hash(), verified: false, reload: Some(cw.bytes.clone()), ..last };
            if let Some(st) = &w.store {
                st.append(&w.id, &amended).map_err(|e| e.to_string())?;
            }
            *sh.log.last_mut().unwrap() = amended;
        }
    }
    let close = cw.window_left().map(|d| Instant::now() + d);
    Ok((w, Start { sim, beat, elig: cw.elig_mask, close, preset }))
}

/// H1: the write-ahead intents of `beat`, if the store holds them.
fn store_pending(w: &ArenaWorld, beat: u32) -> Option<[Intent; MAX_PLAYERS]> {
    let (b, recs) = w.store.as_ref()?.load_pending(&w.id)?;
    (b == beat).then(|| recs.map(Intent::from_bytes))
}

/// `await_gate`, re-read while the purchase list is shorter than the cut (LOW: never replay with fewer drops).
async fn gate_with_drops(chain: &dyn ChainBridge, m: &MatchKeys, beat: u32) -> Result<crate::chain::ChainWorld, crate::chain::ChainError> {
    for _ in 0..20 {
        let g = chain.await_gate(m, beat).await?;
        if g.drops.len() >= g.drop_cut as usize {
            return Ok(g);
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    Err(crate::chain::ChainError::Transport(format!("gate of beat {beat}: the purchase list stays shorter than the cut")))
}

/// Review G3 resync: the chain is more than one beat ahead of the driver (beats it did not see: no `cur_intents`
/// for them). Waits for the chain's current gate, loads its World into `sim` and returns one record per skipped beat
/// (`reload` = the chain World, not verified, not a P0) and the gate state.
async fn resync(chain: &dyn ChainBridge, id: &str, m: &MatchKeys, sim: &mut Sim, from_beat: u32) -> Result<(Vec<BeatRecord>, crate::chain::ChainWorld), String> {
    let g = loop {
        let cw = chain.read_world(m).await.map_err(|e| format!("world {id}: resync read: {e}"))?;
        check_cv(&cw).map_err(|e| format!("world {id}: {e:?}"))?;
        if cw.over == 2 {
            return Err(format!("world {id}: the match was aborted on chain"));
        }
        if cw.gate_reached {
            break cw;
        }
        match chain.await_gate(m, cw.beat.saturating_sub(1)).await {
            Ok(g) => break g,
            Err(crate::chain::ChainError::Ahead { .. }) => continue,
            Err(e) => return Err(format!("world {id}: resync gate: {e}")),
        }
    };
    if g.beat <= from_beat {
        return Err(format!("world {id}: resync: the chain is at beat {}, the gateway at {from_beat}", g.beat));
    }
    sim.drops = g.drops.clone();
    sim.drop_cut = g.drop_cut as usize;
    sim.records = g.cur_intents;
    if !sim.reload(&g.bytes) {
        return Err(format!("world {id}: resync: bad chain World bytes"));
    }
    alert(id, "resync", json!({"from_beat": from_beat, "chain_beat": g.beat, "tick": g.gate_tick}));
    let auto = [Intent::AUTO.to_bytes(); MAX_PLAYERS];
    let recs = (from_beat..g.beat)
        .map(|b| BeatRecord { beat: b, start_tick: g.gate_tick, ticks: 0, intents: if b + 1 == g.beat { g.cur_intents } else { auto }, hash: sim.hash(), live_mask: 0, verified: false, drop_cut: g.drop_cut, drops: g.drops.clone(), reload: Some(g.bytes.clone()) })
        .collect();
    Ok((recs, g))
}

/// The match ends without a champion: aborted on chain (or by the gateway after a P0 it cannot recover from).
fn end_aborted(w: &ArenaWorld, why: &str) {
    {
        let mut sh = w.shared.lock().unwrap();
        if sh.aborted && sh.phase == Phase::Ended {
            return; // already ended (the driver and the Aborted listener can both get here)
        }
        sh.aborted = true;
        sh.phase = Phase::Ended;
        sh.deadline = None;
        sh.ended_at.get_or_insert_with(Instant::now);
        sh.stalled = Some(why.to_string());
    }
    w.aborted.send_replace(true);
    if let Some(st) = &w.store {
        let _ = st.mark_done(&w.id);
    }
    let b = w.shared.lock().unwrap().beat;
    w.internal_event(json!({"event":"phase","phase":"aborted","beat":b,"reason":why}));
}

/// M1: the gateway gives a match up (stuck chain, refused World): abort it on chain (markets refund; best effort)
/// and end the run, so runs finish and the world is not resumed.
async fn give_up(w: &ArenaWorld, chain: &dyn ChainBridge, why: &str) {
    if let Err(e) = chain.abort(&w.m, why).await {
        alert(&w.id, "abort_failed", json!({"error": e.to_string()}));
    }
    end_aborted(w, why);
}

fn alert(world: &str, what: &str, detail: Value) {
    // one JSON line per incident (doc 04 §11); never carries secrets, salts or keys
    eprintln!("{}", json!({"level": "alert", "world": world, "what": what, "detail": detail}));
}

/// The beat loop: open → collect (deadline) → resolve through the chain → publish. Runs until the match is DONE.
pub async fn drive(w: Arc<ArenaWorld>, chain: Arc<dyn ChainBridge>, key: Arc<SaltKey>, pace: Pacing) {
    let sim = Sim::new_match(w.maps.clone(), w.setup);
    let elig = w.agent_mask;
    // beat 0's window: the deadline start_sim set on chain (G4), when the World carries slots
    let close = chain.read_world(&w.m).await.ok().and_then(|cw| cw.window_left()).map(|d| Instant::now() + d);
    drive_from(w, chain, key, pace, Start { sim, beat: 0, elig, close, preset: None }).await
}

/// [`drive`] from a given start (a restored world).
pub async fn drive_from(w: Arc<ArenaWorld>, chain: Arc<dyn ChainBridge>, key: Arc<SaltKey>, pace: Pacing, start: Start) {
    let Start { mut sim, mut elig, mut beat, close, mut preset } = start;
    let mut prev_unverified = false;
    let mut chain_close = close;
    let mut play_until = Instant::now();
    // chain confirmations → the ticker (best effort; they may arrive after their beat's frames)
    {
        let w2 = w.clone();
        let mut rx = chain.subscribe();
        tokio::spawn(async move {
            loop {
                let e = match rx.recv().await {
                    Ok(e) => e,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                };
                let (m, v, b) = match &e {
                    ChainEvent::IntentCommitted { m, beat, slot, tx, .. } => (*m, json!({"t":"chain","kind":"commit","beat":beat,"slot":slot,"tx":tx.0}), *beat),
                    ChainEvent::IntentRevealed { m, beat, slot, tx, .. } => (*m, json!({"t":"chain","kind":"reveal","beat":beat,"slot":slot,"tx":tx.0}), *beat),
                    ChainEvent::BeatAdvanced { m, beat, tx, .. } => (*m, json!({"t":"chain","kind":"advance","beat":beat,"tx":tx.0}), *beat),
                    ChainEvent::Settled { m, tx, .. } => (*m, json!({"t":"chain","kind":"settle","tx":tx.0}), u32::MAX),
                    ChainEvent::Aborted { m, tx } => {
                        if *m != w2.m {
                            continue;
                        }
                        // bridge-api v1.2: the match was aborted; the driver stops at its next await
                        alert(&w2.id, "chain_aborted", json!({"tx": tx.0}));
                        let b = w2.shared.lock().unwrap().beat;
                        w2.publish(b, &json!({"t":"chain","kind":"abort","tx":tx.0}));
                        // M1: ends the run even when the driver already stopped (stuck / refused)
                        end_aborted(&w2, "aborted on chain");
                        w2.wake.notify_waiters();
                        break;
                    }
                    _ => continue,
                };
                if m != w2.m {
                    continue;
                }
                if let Some(tx) = v["tx"].as_str() {
                    let mut sh = w2.shared.lock().unwrap();
                    sh.last_tx = Some(tx.to_string());
                    if b == u32::MAX {
                        sh.settled = true;
                    }
                }
                let b = if b == u32::MAX { w2.shared.lock().unwrap().beat } else { b };
                w2.publish(b, &v);
                if w2.shared.lock().unwrap().settled {
                    break;
                }
            }
        });
    }
    // frames.md v1.1: chaos / market (settled) / crown messages from the bridge's pushes
    tokio::spawn(crate::spectate::listen(w.clone(), chain.subscribe()));
    let mut aborted_rx = w.aborted.subscribe();
    while !sim.done() {
        if *aborted_rx.borrow() {
            end_aborted(&w, "aborted on chain");
            return;
        }
        let live = sim.live_mask(w.agent_mask);
        // W5 R-2: a `phase: round` event when a new round's first beat opens (house runners learn the mode change)
        let rn = frames::round_no(&sim.w);
        let new_round = {
            let mut sh = w.shared.lock().unwrap();
            let changed = sh.last_round != rn;
            sh.last_round = rn;
            changed
        };
        if new_round {
            w.internal_event(json!({"event":"phase","phase":"round","round":rn,"beat":beat}));
        }
        let preset_now = preset.take();
        // open the beat. G4: the local window never runs past the chain's deadline (minus the margin)
        let deadline = decision_close(Instant::now(), pace.deadline, pace.margin, chain_close.take());
        let deadline_s = deadline.saturating_duration_since(Instant::now()).as_secs_f32();
        let thoughts = {
            let mut sh = w.shared.lock().unwrap();
            sh.world = sim.w;
            sh.beat = beat;
            sh.live = live;
            sh.phase = if live != 0 { Phase::Decide } else { Phase::Resolving };
            sh.deadline = (live != 0).then_some(deadline);
            let next = std::mem::take(&mut sh.next_subs);
            let held: Vec<Option<Submission>> = std::mem::take(&mut sh.subs).into_iter().map(|x| x.filter(|x| x.hold > 0).map(|mut x| {
                x.hold -= 1;
                x.say = None;
                x.thought = None;
                x
            })).collect();
            for (s, x) in held.into_iter().enumerate() {
                if let Some(x) = x {
                    if live >> s & 1 == 1 && sim.validate(s, x.intent) == x.intent {
                        sh.subs[s] = Some(x);
                    }
                }
            }
            for (s, x) in next.into_iter().enumerate() {
                // a queued act counts if its seat is live now and the intent is still valid on this gate World
                if let Some(x) = x {
                    if live >> s & 1 == 1 && sim.validate(s, x.intent) == x.intent {
                        sh.subs[s] = Some(x);
                    }
                }
            }
            sh.thoughts.iter().map(|(s, t)| json!({"slot": s, "text": t})).collect::<Vec<_>>()
        };
        w.opened.send_replace(beat + 1);
        if live != 0 && preset_now.is_some() {
            // H1: this beat's intents were committed before a restart: no new window, the same intents again
            alert(&w.id, "beat_resumed_preset", json!({"beat": beat}));
        } else if live != 0 {
            // v1.1: the gate World (`world_bytes`, at `tick`) so 3D hazards are exact at every decision beat
            w.publish(beat, &json!({"t":"beat","beat":beat,"phase":"decide","deadline_s":deadline_s,"thoughts":thoughts,"tick":sim.w.tick,"world_bytes":frames::b64(&sim.to_bytes())}));
            let seats: Vec<String> = (0..MAX_PLAYERS).filter(|s| live >> s & 1 == 1).map(|s| w.seat_id(s)).collect();
            w.internal_event(json!({"event":"beat_open","beat":beat,"deadline_s":deadline_s,"seats":seats}));
            loop {
                let all = {
                    let sh = w.shared.lock().unwrap();
                    (0..MAX_PLAYERS).all(|s| live >> s & 1 == 0 || sh.subs[s].is_some())
                };
                let not_before = if pace.realtime { play_until } else { Instant::now() };
                if all && Instant::now() >= not_before {
                    break;
                }
                let until = if all { not_before } else { deadline };
                if Instant::now() >= deadline || *aborted_rx.borrow() {
                    break;
                }
                tokio::select! {
                    _ = w.wake.notified() => {}
                    _ = tokio::time::sleep_until(until.into()) => {}
                }
            }
        } else if pace.realtime {
            tokio::time::sleep_until(play_until.into()).await;
        }
        // close
        let (chosen, subs) = {
            let mut sh = w.shared.lock().unwrap();
            sh.phase = Phase::Resolving;
            sh.deadline = None;
            let subs = sh.subs.clone();
            let chosen: [Option<Intent>; MAX_PLAYERS] = match preset_now {
                Some(p) => core::array::from_fn(|s| Some(p[s])),
                None => core::array::from_fn(|s| subs[s].as_ref().map(|x| x.intent)),
            };
            (chosen, subs)
        };
        // H1 write-ahead: the beat's validated intents reach the disk before any commit goes out, so a restart re-sends
        // the same commitments (salts are HMAC-derived; only (code, arg) per seat is stored)
        if let Some(st) = &w.store {
            if let Err(e) = st.save_pending(&w.id, beat, &validated(&sim, elig, &chosen).map(|i| i.to_bytes())) {
                alert(&w.id, "store_pending_failed", json!({"beat": beat, "error": e.to_string()}));
            }
        }
        let mut out: Vec<Value> = Vec::new();
        let mut attempts = 0u32;
        let r = loop {
            out.clear();
            // v1.1 derived events (bump / lid_open / near_miss / chaos), seeded from this attempt's gate World
            let mut derive = crate::spectate::Deriver::new(&sim.w, &w.maps);
            let f = |s: &Sim, o: &crate::sim::TickOut| {
                out.extend(frames::events(s, o));
                out.extend(derive.tick(s));
                out.push(frames::frame(s, beat, false));
            };
            // G2: the first attempt runs the beat; a retry resumes it from the chain (skips what already landed)
            let res = tokio::select! {
                r = async {
                    if attempts == 0 {
                        run_beat(chain.as_ref(), &w.m, &key, &mut sim, w.agent_mask, elig, beat, &chosen, f).await
                    } else {
                        resume_beat(chain.as_ref(), &w.m, &key, &mut sim, w.agent_mask, elig, beat, &chosen, f).await
                    }
                } => r,
                // (the watch::Ref of wait_for must be dropped before end_aborted writes the channel)
                _ = async { let _ = aborted_rx.wait_for(|a| *a).await; } => {
                    end_aborted(&w, "aborted on chain");
                    return;
                }
            };
            attempts += 1;
            match res {
                Ok(r) => break Some(r),
                Err(BeatError::Chain(crate::chain::ChainError::BridgeAuth)) => {
                    // a configuration error (wrong ARENA_BRIDGE_TOKEN): fail loudly, never retry, nothing to abort with
                    alert(&w.id, "bridge_auth", json!({"beat": beat, "error": "the bridge refused the gateway's token"}));
                    end_aborted(&w, "the bridge refused the gateway's token (ARENA_BRIDGE_TOKEN)");
                    return;
                }
                Err(BeatError::Chain(e)) => {
                    alert(&w.id, "chain_error", json!({"beat": beat, "attempt": attempts, "error": e.to_string()}));
                    if attempts >= pace.max_attempts {
                        // never loop forever: give the match up and abort it (M1; the bridge's stuck verdict, A4 §4)
                        alert(&w.id, "beat_stuck", json!({"beat": beat, "attempts": attempts}));
                        give_up(&w, chain.as_ref(), &format!("beat {beat} stuck after {attempts} attempts: {e}")).await;
                        return;
                    }
                    w.shared.lock().unwrap().stalled = Some(format!("chain error at beat {beat}: {e}"));
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                Err(BeatError::Behind { chain_beat }) => {
                    // G3: the chain is ahead by more than this beat: take its World (not a P0)
                    if prev_unverified {
                        // M5: the previous beat was never verified and now cannot be: a suspected P0 (the chain bytes
                        // are recorded with the resync)
                        alert(&w.id, "p0_suspect", json!({"beat": beat - 1, "chain_beat": chain_beat}));
                    }
                    match resync(chain.as_ref(), &w.id, &w.m, &mut sim, beat).await {
                        Ok((recs, g)) => {
                            w.publish(beat, &json!({"t":"reload","beat":beat,"tick":g.gate_tick,"hash":format!("{:016x}", sim.hash()),"world_bytes":frames::b64(&sim.to_bytes()),"resync":true}));
                            let mut sh = w.shared.lock().unwrap();
                            for rec in recs {
                                if let Some(st) = &w.store {
                                    if let Err(e) = st.append(&w.id, &rec) {
                                        alert(&w.id, "store_append_failed", json!({"beat": rec.beat, "error": e.to_string()}));
                                    }
                                }
                                sh.log.push(rec);
                                sh.moves += 1;
                            }
                            sh.last_applied = g.cur_intents;
                            sh.world = sim.w;
                            sh.stalled = None;
                            drop(sh);
                            w.resolved.send_replace(g.beat);
                            chain_close = g.window_left().map(|d| Instant::now() + d);
                            elig = g.elig_mask;
                            beat = g.beat;
                            let _ = chain_beat;
                            break None;
                        }
                        Err(e) => {
                            alert(&w.id, "resync_failed", json!({"beat": beat, "chain_beat": chain_beat, "error": e}));
                            give_up(&w, chain.as_ref(), &e).await;
                            return;
                        }
                    }
                }
                Err(BeatError::CommitMismatch { slot }) => {
                    // CP-04: a commitment the gateway did not make sits in the seat's ring: the seat's key is
                    // compromised. P0: abort the match on chain (markets refund), stop.
                    alert(&w.id, "P0_commit_mismatch", json!({"beat": beat, "slot": slot}));
                    w.shared.lock().unwrap().p0 += 1;
                    if let Err(e) = chain.abort(&w.m, "commit_mismatch").await {
                        alert(&w.id, "abort_failed", json!({"beat": beat, "error": e.to_string()}));
                    }
                    end_aborted(&w, &format!("P0: commitment mismatch on seat {slot} at beat {beat}; match aborted"));
                    return;
                }
                Err(BeatError::Over { over }) => {
                    alert(&w.id, "chain_over", json!({"beat": beat, "over": over}));
                    end_aborted(&w, &format!("the chain refused beat {beat}: match over (over = {over})"));
                    return;
                }
                Err(e) => {
                    // core version, unreadable World / intents: the gateway cannot verify this match (M1: end it)
                    alert(&w.id, "beat_refused", json!({"beat": beat, "error": format!("{e:?}")}));
                    give_up(&w, chain.as_ref(), &format!("beat {beat} refused: {e:?}")).await;
                    return;
                }
            }
        };
        let Some(r) = r else {
            prev_unverified = false;
            continue;
        };
        prev_unverified = matches!(r.verify, Verify::Unverified { .. });
        if r.intents_assert != 0 {
            // G1: the chain applied other intents than the gateway's reveal results said (a lost response); the
            // preview used the chain's, so this is a log line, not a P0
            alert(&w.id, "intents_assert", json!({"beat": beat, "seats": r.intents_assert, "not_landed": r.not_landed}));
        }
        for v in &out {
            w.publish(beat, v);
        }
        let verified = matches!(r.verify, Verify::Ok { .. });
        let p0 = matches!(r.verify, Verify::Mismatch { .. });
        match r.verify {
            Verify::Ok { hash } => w.publish(beat, &json!({"t":"verify","beat":beat,"tick":sim.w.tick,"hash":format!("{hash:016x}"),"ok":true})),
            Verify::Mismatch { preview, chain: ch, tick, intents_differ } => {
                alert(&w.id, "P0_chain_mismatch", json!({"beat": beat, "tick": tick, "preview": format!("{preview:016x}"), "chain": format!("{ch:016x}"), "intents_differ": intents_differ}));
                w.publish(beat, &json!({"t":"reload","beat":beat,"tick":tick,"hash":format!("{ch:016x}"),"world_bytes":frames::b64(&sim.to_bytes())}));
            }
            Verify::Unverified { chain_beat } => {
                // G3: someone advanced the next beat before we read this gate; the next beat verifies both
                alert(&w.id, "gate_unverified", json!({"beat": beat, "chain_beat": chain_beat}));
                w.publish(beat, &json!({"t":"verify","beat":beat,"tick":sim.w.tick,"hash":format!("{:016x}", sim.hash()),"ok":false,"unverified":true}));
            }
        }
        // v1.1: radio (house `say` lines) and market odds
        crate::spectate::after_beat(&w, beat, &subs, &out);
        tokio::spawn(crate::spectate::poll_markets(w.clone(), chain.clone(), beat)); // off the critical path
        // log line per beat (doc 04 §11)
        for (s, sub) in subs.iter().enumerate() {
            if r.live_mask >> s & 1 == 1 {
                let src = sub.as_ref().map_or(Source::Auto, |x| if Intent::from_bytes(r.applied[s]).is_auto() { Source::Auto } else { x.source });
                println!("{}", json!({"world": w.id, "round": frames::round_no(&sim.w), "beat": beat, "seat": w.seat_id(s), "intent": w.render(r.applied[s]), "source": src}));
            }
        }
        let rec = BeatRecord { beat, start_tick: r.start_tick, ticks: r.ticks, intents: r.applied, hash: sim.hash(), live_mask: r.live_mask, verified, drop_cut: r.drop_cut, drops: r.drops.clone(), reload: p0.then(|| sim.to_bytes()) };
        if let Some(st) = &w.store {
            if let Err(e) = st.append(&w.id, &rec) {
                alert(&w.id, "store_append_failed", json!({"beat": beat, "error": e.to_string()}));
            }
        }
        {
            let mut sh = w.shared.lock().unwrap();
            sh.log.push(rec);
            sh.last_applied = r.applied;
            sh.moves += 1;
            sh.onchain = Some(OnchainBeat { beat, committed: r.not_landed.is_empty(), revealed: r.not_landed.is_empty(), advanced: true, verified });
            if p0 {
                sh.p0 += 1;
            }
            sh.stalled = None;
            sh.thoughts = subs.iter().enumerate().filter_map(|(s, x)| x.as_ref().and_then(|x| x.thought.clone()).map(|t| (s as u8, t))).collect();
            for (s, x) in subs.iter().enumerate() {
                if let Some(say) = x.as_ref().and_then(|x| x.say.clone()) {
                    sh.radio.push_back((w.seat_id(s), say));
                    while sh.radio.len() > 3 {
                        sh.radio.pop_front();
                    }
                }
            }
            for v in &out {
                if v["t"] == "event" {
                    if let (Some(k), Some(a)) = (v["kind"].as_str(), v["a"].as_u64()) {
                        if crate::spectate::DERIVED.contains(&k) {
                            continue; // v1.1 derived kinds: in the player views only (spectate::SpectState::events_for)
                        }
                        sh.events.push_back(format!("{k}: {}", w.seat_id(a as usize)));
                        while sh.events.len() > 20 {
                            sh.events.pop_front();
                        }
                        if k == "eliminate" {
                            sh.eliminations.push((beat, a as u8));
                        }
                        // highlight candidates: a fixed weight per event kind (no judgement of play quality)
                        let drama = match k {
                            "eliminate" => 0.9,
                            "fall" => 0.6,
                            "qualify" => 0.5,
                            "star" => 0.3,
                            _ => 0.0,
                        };
                        if drama > 0.0 && w.seats.get(a as usize).is_some_and(|s| s.kind != Kind::Bot) {
                            sh.hl_seq += 1;
                            let h = Highlight { id: format!("h{}", sh.hl_seq), kind: k.to_string(), actors: vec![w.seat_id(a as usize)], drama, beat };
                            sh.highlights.push_back(h);
                            while sh.highlights.len() > 20 {
                                sh.highlights.pop_front();
                            }
                        }
                    }
                }
            }
            sh.world = sim.w;
            if sim.done() {
                sh.phase = Phase::Ended;
                sh.ended_at = Some(Instant::now());
                sh.champion = (sim.w.dir.champion < MAX_PLAYERS as u8).then_some(sim.w.dir.champion);
            }
        }
        w.resolved.send_replace(beat + 1);
        w.internal_event(json!({"event":"beat_resolved","beat":beat}));
        play_until = play_until.max(Instant::now()) + Duration::from_millis(r.ticks as u64 * 1000 / 30);
        elig = r.next_elig;
        chain_close = r.next_close;
        beat += 1;
    }
    if *aborted_rx.borrow() {
        end_aborted(&w, "aborted on chain");
        return;
    }
    if let Some(st) = &w.store {
        let _ = st.mark_done(&w.id);
    }
    {
        // M2: the match can reach DONE outside the per-beat path (a resync at DONE, a restore of a finished World)
        let mut sh = w.shared.lock().unwrap();
        sh.world = sim.w;
        sh.phase = Phase::Ended;
        sh.deadline = None;
        sh.ended_at.get_or_insert_with(Instant::now);
        sh.champion = (sim.w.dir.champion < MAX_PLAYERS as u8).then_some(sim.w.dir.champion);
    }
    let champ = w.shared.lock().unwrap().champion;
    w.publish(beat, &json!({"t":"event","tick":sim.w.tick,"kind":"champion","a":champ}));
    w.internal_event(json!({"event":"phase","phase":"ended","round":frames::round_no(&sim.w)}));
}
