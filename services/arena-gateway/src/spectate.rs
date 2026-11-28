//! frames.md **v1.1** (additive over the frozen W2-0 v1; old clients ignore every new field and message):
//! - derived event kinds `bump`, `lid_open`, `near_miss` and the `chaos` ingest event ([`Deriver`]): pure functions of
//!   the previewed World sequence (rush-core untouched), seeded from the beat's gate World so every attempt of a beat
//!   and every replay of it derives the same events;
//! - `round_start` with its real tick, `world_bytes`, `mode`, `variant`, `round` ([`round_start`]);
//! - the `market`, `chaos`, `crown` and `radio` messages ([`market`], [`chaos`], [`crown_settled`], [`crown_vault`],
//!   [`radio`]).

use crate::chain::markets::MarketView;
use crate::frames::{b64, mode_name, round_no};
use crate::sim::{map_id_of, MapSet, Sim};
use rush_core::hazards::defs::{HazardType, LidGridDef};
use rush_core::hazards::lid::{lid_solid, LidState, MAX_LIDS_PER_GRID};
use rush_core::mapblob::MapView;
use rush_core::motor::flag;
use rush_core::world::{World, MAX_PLAYERS};
use serde_json::{json, Value};

/// The schema string on the snapshot (`"schema"`). The integer `v` stays 1: v1.1 is additive.
pub const SCHEMA: &str = "frames/1.1";
/// `a` for "no actor" (as `round_end`).
pub const NO_ACTOR: u8 = 255;
/// Bump hysteresis: a pair touching (capsules overlap: horizontal distance < 2 r, |dy| < 1 m) is one contact until
/// they are this much further apart again.
pub const BUMP_RELEASE_MM: i64 = 200;
/// The vertical band of [`rush_core::world::separate`] (players further apart in y never touch).
const SEP_DY_MM: i32 = 1000;

/// Chaos Drop kind names (`rush_core::drops::kind`): (wire key, label).
pub fn drop_name(kind: u8) -> (&'static str, &'static str) {
    match kind {
        1 => ("lid_frenzy", "Lid Frenzy"),
        2 => ("bumper_rain", "Bumper Rain"),
        3 => ("wind_gust", "Wind Gust"),
        4 => ("sweeper_rush", "Sweeper Rush"),
        _ => ("unknown", "Chaos Drop"),
    }
}

fn eligible(w: &World, s: usize) -> bool {
    let p = &w.players[s];
    p.active() && !p.m.has(flag::RESPAWNING) && rush_core::rules::collides(w, s)
}

fn radius(w: &World) -> i64 {
    w.motor_config(&rush_core::config::MovementParams::default()).radius as i64
}

fn dist2(w: &World, i: usize, j: usize) -> Option<i64> {
    let (a, b) = (w.players[i].m.pos, w.players[j].m.pos);
    if (a.y - b.y).abs() >= SEP_DY_MM {
        return None;
    }
    let (dx, dz) = ((a.x - b.x) as i64, (a.z - b.z) as i64);
    Some(dx * dx + dz * dz)
}

/// The lid grids of the World's map: (first global lid index, def). Lid Flip only, else empty.
fn grids(w: &World, maps: &MapSet) -> Vec<(usize, LidGridDef)> {
    if w.round.mode != rush_core::mapblob::mode::FINAL {
        return Vec::new();
    }
    let Some(b) = maps.by_id(map_id_of(w)) else { return Vec::new() };
    let Ok(map) = MapView::new(b) else { return Vec::new() };
    let hz = w.hazards(&map);
    let mut at = 0;
    (0..hz.count(HazardType::LidFlip))
        .map(|g| {
            let d = hz.lid_grid(g);
            let r = (at, d);
            at += (d.count() as usize).min(MAX_LIDS_PER_GRID);
            r
        })
        .collect()
}

fn nibble(l: &[u8], i: usize) -> Option<LidState> {
    l.get(i / 2).map(|b| LidState::from_u8((b >> ((i & 1) * 4)) & 0xF))
}

/// The global lid under each player's feet (−1: none).
fn under(w: &World, gs: &[(usize, LidGridDef)]) -> [i32; MAX_PLAYERS] {
    core::array::from_fn(|s| {
        if !eligible(w, s) {
            return -1;
        }
        let p = w.players[s].m.pos;
        gs.iter().find_map(|(at, d)| {
            let l = d.lid_under(p.x, p.y, p.z);
            (l >= 0 && (l as usize) < MAX_LIDS_PER_GRID).then_some(*at as i32 + l)
        }).unwrap_or(-1)
    })
}

/// Derives the v1.1 event kinds from consecutive previewed Worlds.
/// - `bump` `{a, b}`: two players start touching (capsules overlap as in `world::separate`); `a` = the faster one
///   (horizontal speed; tie → lower slot), `b` = the one bumped. One event per contact (hysteresis
///   [`BUMP_RELEASE_MM`]).
/// - `lid_open` `{a, lid}`: the lid under `a`'s feet flipped open (Lid Flip; `lid` = index in `frame.lids` order).
/// - `near_miss` `{a, lid}`: the lid `a` stepped off at most [`NEAR_MISS_TICKS`] ago flipped open while `a` stands on
///   a solid lid ("off it just in time"). Only steps seen in the same beat count (the seed knows no earlier step).
/// - `chaos` `{a: 255, drop, name, index, at}`: a bought Chaos Drop entered the World (`at` = its effect tick).
pub struct Deriver {
    contact: [u16; MAX_PLAYERS],
    lids: Option<Vec<u8>>,
    under: [i32; MAX_PLAYERS],
    /// The lid each player last stepped off and the tick it did (−1: none seen this beat).
    left: [(i32, u32); MAX_PLAYERS],
    queued: usize,
}

/// `near_miss` window: a lid flipping open this soon (0.5 s) after a player stepped off it.
pub const NEAR_MISS_TICKS: u32 = 15;

impl Deriver {
    /// Seeded from the World at the beat's gate: pairs already within the release distance count as touching,
    /// so a beat never opens with a bump that started before it.
    pub fn new(w: &World, maps: &MapSet) -> Deriver {
        let r2 = (2 * radius(w) + BUMP_RELEASE_MM).pow(2);
        let mut contact = [0u16; MAX_PLAYERS];
        for (i, c) in contact.iter_mut().enumerate() {
            for j in i + 1..MAX_PLAYERS {
                if eligible(w, i) && eligible(w, j) && dist2(w, i, j).is_some_and(|d| d < r2) {
                    *c |= 1 << j;
                }
            }
        }
        let gs = grids(w, maps);
        Deriver { contact, lids: crate::frames::lids(w, maps), under: under(w, &gs), left: [(-1, 0); MAX_PLAYERS], queued: rush_core::drops::queued(&w.drop_queue) }
    }

    /// The events of the tick that produced `s.w` (call once per tick, in order).
    pub fn tick(&mut self, s: &Sim) -> Vec<Value> {
        let w = &s.w;
        let mut out = Vec::new();
        // bumps
        let r = radius(w);
        let (touch, release) = ((2 * r).pow(2), (2 * r + BUMP_RELEASE_MM).pow(2));
        for i in 0..MAX_PLAYERS {
            for j in i + 1..MAX_PLAYERS {
                let on = self.contact[i] >> j & 1 == 1;
                let d = if eligible(w, i) && eligible(w, j) { dist2(w, i, j) } else { None };
                match d {
                    Some(d) if d < touch && !on => {
                        self.contact[i] |= 1 << j;
                        let sp = |k: usize| {
                            let v = w.players[k].m.vel;
                            v.x as i64 * v.x as i64 + v.z as i64 * v.z as i64
                        };
                        let (a, b) = if sp(j) > sp(i) { (j, i) } else { (i, j) };
                        out.push(json!({"t": "event", "tick": w.tick, "kind": "bump", "a": a, "b": b}));
                    }
                    Some(d) if d < release => {}
                    _ => self.contact[i] &= !(1 << j),
                }
            }
        }
        // lids
        let gs = grids(w, s.maps());
        let now = crate::frames::lids(w, s.maps());
        if let (Some(prev), Some(cur)) = (&self.lids, &now) {
            let n = cur.len().min(prev.len()) * 2;
            let opened = |i: usize| nibble(prev, i).is_some_and(lid_solid) && nibble(cur, i) == Some(LidState::Flipped);
            if (0..n).any(opened) {
                for p in 0..MAX_PLAYERS {
                    if !eligible(w, p) {
                        continue;
                    }
                    let u = self.under[p];
                    if u >= 0 && opened(u as usize) {
                        out.push(json!({"t": "event", "tick": w.tick, "kind": "lid_open", "a": p, "lid": u}));
                        continue;
                    }
                    let (l, at) = self.left[p];
                    if l >= 0 && opened(l as usize) && w.tick.wrapping_sub(at) <= NEAR_MISS_TICKS && u >= 0 && nibble(cur, u as usize).is_some_and(lid_solid) {
                        out.push(json!({"t": "event", "tick": w.tick, "kind": "near_miss", "a": p, "lid": l}));
                    }
                }
            }
        }
        let un = under(w, &gs);
        for (p, &u) in un.iter().enumerate() {
            if self.under[p] >= 0 && u != self.under[p] {
                self.left[p] = (self.under[p], w.tick);
            }
        }
        self.lids = now;
        self.under = un;
        // chaos: a drop entered the World this tick
        let q = rush_core::drops::queued(&w.drop_queue);
        if q > self.queued {
            for i in self.queued..q {
                let d = w.drop_queue[i];
                let (key, name) = drop_name(d.kind);
                out.push(json!({"t": "event", "tick": w.tick, "kind": "chaos", "a": NO_ACTOR, "drop": key, "name": name, "index": i, "at": d.tick}));
            }
        }
        self.queued = q;
        out
    }
}

/// `{"t":"event","kind":"round_start",…}` for the tick that loaded the round's map: the real tick (the tick of the
/// frame that follows), the World after that tick (`world_bytes`: round params, seed, drop queue), `mode`, `variant`
/// and the round number shown.
pub fn round_start(s: &Sim, map_key: u8) -> Value {
    let w = &s.w;
    json!({"t": "event", "tick": w.tick, "kind": "round_start", "map_key": map_key, "round": round_no(w), "mode": mode_name(w.round.mode),
        "variant": w.variant, "world_bytes": b64(&s.to_bytes())})
}

/// The Market whose odds are THE odds (`t: "market"`): Champion when it has a pool, else FinalWinner when it has
/// one, else none. A v1.0 client keeps the odds of the last `market` message, so only this one is sent as `market`;
/// every other Market goes out as `market_book` (a type v1.0 clients ignore).
pub fn primary_k(markets: &[MarketView]) -> Option<u8> {
    let has = |k: u8| markets.iter().any(|m| m.k == k && m.pool > 0);
    [0u8, 1].into_iter().find(|&k| has(k))
}

/// `market` (the primary Market, see [`primary_k`]) or `market_book` (any other): one Market of the match with the
/// odds per seat id (only backed seats; numbers only, so a v1.0 parser that reads `odds` as `{id: number}` keeps
/// working). Amounts are strings (u64 micro-RUSH, devnet test chips).
pub fn market(seat_id: impl Fn(usize) -> String, beat: u32, mk: &MarketView, primary: bool) -> Value {
    let mut odds = serde_json::Map::new();
    for o in 0..MAX_PLAYERS {
        if let Some(x) = mk.odds(o) {
            odds.insert(seat_id(o), json!(x));
        }
    }
    let mut v = json!({"t": if primary { "market" } else { "market_book" }, "beat": beat, "k": mk.k, "market": mk.name(), "status": mk.status_name(), "pool": mk.pool.to_string(),
        "stake": mk.stake.iter().map(|x| x.to_string()).collect::<Vec<_>>(), "bets": mk.n_bets, "label": mk.label, "odds": odds});
    if mk.status >= crate::chain::markets::status::SETTLED {
        v["winners"] = (0..MAX_PLAYERS).filter(|s| mk.winners >> s & 1 == 1).map(&seat_id).collect::<Vec<_>>().into();
        v["refund"] = Value::from(mk.refund == 1);
    }
    v
}

/// `chaos`: a Chaos Drop was bought (bridge `DropBought`). It enters the World at the first tick of the beat whose
/// `advance_beat` cut takes it in; the `event` kind `chaos` marks that tick.
pub fn chaos(beat: u32, index: u8, kind: u8, by: &str, tick: u32, beat_seen: Option<u32>) -> Value {
    let (key, name) = drop_name(kind);
    let mut v = json!({"t": "chaos", "beat": beat, "index": index, "drop": key, "kind_id": kind, "name": name, "buyer": by, "tick": tick});
    if let Some(b) = beat_seen {
        v["beat_seen"] = b.into();
    }
    v
}

/// `crown` stage `settled`: the match was finalized with its receipt (bridge `Settled`; `tx` = the finalize tx).
pub fn crown_settled(champion: Option<(u8, String, String)>, tx: &str) -> Value {
    let mut v = json!({"t": "crown", "stage": "settled", "tx": tx});
    if let Some((slot, id, name)) = champion {
        v["champion"] = slot.into();
        v["id"] = id.into();
        v["name"] = name.into();
    }
    v
}

/// `crown` stage `vault`: the agent champion's Crown was minted to the ArenaVault (bridge `CrownToVault`).
pub fn crown_vault(champion: Option<(u8, String, String)>, asset: &str, vault: &str, tx: &str) -> Value {
    let mut v = json!({"t": "crown", "stage": "vault", "asset": asset, "vault": vault, "tx": tx});
    if let Some((slot, id, name)) = champion {
        v["champion"] = slot.into();
        v["id"] = id.into();
        v["name"] = name.into();
    }
    v
}

/// `radio`: a house agent's `say` line of the beat that just resolved (moderated by the house runner; ≤ 120 chars).
pub fn radio(beat: u32, slot: usize, id: &str, text: &str) -> Value {
    json!({"t": "radio", "beat": beat, "slot": slot, "from": id, "text": text})
}

// ------------------------------------------------------------------ driver side

/// A Chaos Drop purchase as the bridge reported it.
#[derive(Clone, Debug)]
pub struct ChaosBuy {
    pub index: u8,
    pub kind: u8,
    pub by: String,
    pub beat_seen: Option<u32>,
}

/// What the v1.1 messages need between beats (in [`crate::arena::Shared`]).
#[derive(Clone, Debug, Default)]
pub struct SpectState {
    /// The match's Markets as last read (k order as returned).
    pub markets: Vec<MarketView>,
    /// The beat a `market` message last went out at (re-sent within the 10-beat ring so a late joiner gets it).
    pub market_at: Option<u32>,
    /// A Markets read is in flight ([`poll_markets`]).
    pub polling: bool,
    pub drops: Vec<ChaosBuy>,
    /// The last derived actor events (beat, kind, a, b) for the player views (W5 R-6 `bumped_by`).
    pub recent: std::collections::VecDeque<(u32, &'static str, u8, u8)>,
}

/// The derived kinds (never in the global `events` list of the views: a league match has ~100 bumps).
pub const DERIVED: [&str; 4] = ["bump", "lid_open", "near_miss", "chaos"];

impl SpectState {
    /// The caster view's `odds` (W5 R-7): the Champion market's odds per seat id; in the Final, the FinalWinner
    /// market's when it has a pool and Champion has none.
    pub fn odds(&self, seat_id: impl Fn(usize) -> String) -> Value {
        let Some(mk) = primary_k(&self.markets).and_then(|k| self.markets.iter().find(|m| m.k == k)) else { return json!({}) };
        let mut o = serde_json::Map::new();
        for s in 0..MAX_PLAYERS {
            if let Some(x) = mk.odds(s) {
                o.insert(seat_id(s), json!(x));
            }
        }
        Value::Object(o)
    }

    /// The player view's own derived events of the last resolved beat (`last` = that beat): `bumped_by: <rival>`
    /// when a rival bumped this seat, `bumped: <rival>` when it bumped one, `lid_open: <you>` / `near_miss: <you>`.
    pub fn events_for(&self, slot: usize, last: u32, seat_id: impl Fn(usize) -> String) -> Vec<String> {
        self.recent
            .iter()
            .filter(|(b, ..)| *b == last)
            .filter_map(|&(_, k, a, b)| match k {
                "bump" if b as usize == slot => Some(format!("bumped_by: {}", seat_id(a as usize))),
                "bump" if a as usize == slot => Some(format!("bumped: {}", seat_id(b as usize))),
                "lid_open" | "near_miss" if a as usize == slot => Some(format!("{k}: {}", seat_id(slot))),
                _ => None,
            })
            .take(5)
            .collect()
    }

    /// The caster view's `chaos_queue`: purchases not in the World yet (`queued` = drops the World holds).
    pub fn chaos_queue(&self, queued: usize) -> Value {
        self.drops
            .iter()
            .filter(|d| d.index as usize >= queued)
            .map(|d| {
                let (key, name) = drop_name(d.kind);
                json!({"index": d.index, "drop": key, "name": name, "buyer": d.by})
            })
            .collect::<Vec<_>>()
            .into()
    }
}

fn champion_of(w: &crate::arena::ArenaWorld, slot: u8) -> Option<(u8, String, String)> {
    ((slot as usize) < MAX_PLAYERS).then(|| (slot, w.seat_id(slot as usize), w.seats.get(slot as usize).map_or_else(|| format!("Slot {slot}"), |s| s.name.clone())))
}

/// One chain push for the v1.1 messages (`chaos`, `market` after settle, `crown`). Other events: nothing.
pub fn on_chain(w: &crate::arena::ArenaWorld, e: &crate::chain::ChainEvent) {
    use crate::chain::ChainEvent as E;
    let beat = || w.shared.lock().unwrap().beat;
    match e {
        E::DropBought { m, index, kind, by, tick, beat_seen } if *m == w.m => {
            {
                let mut sh = w.shared.lock().unwrap();
                if sh.spect.drops.iter().any(|d| d.index == *index) {
                    return; // a repeated push
                }
                sh.spect.drops.push(ChaosBuy { index: *index, kind: *kind, by: by.clone(), beat_seen: *beat_seen });
            }
            let b = beat();
            w.publish(b, &chaos(b, *index, *kind, by, *tick, *beat_seen));
        }
        E::MarketsSettled { m, markets, .. } if *m == w.m => {
            let b = beat();
            let mut send = Vec::new();
            {
                let mut sh = w.shared.lock().unwrap();
                for x in markets {
                    let Some(st) = x.status else { continue };
                    let mut mk = sh.spect.markets.iter().find(|v| v.k == x.k).cloned().unwrap_or(MarketView { k: x.k, match_account: w.m.match_, ..Default::default() });
                    mk.status = st;
                    mk.label = x.label;
                    mk.refund = x.refund;
                    mk.winners = x.winners;
                    mk.pool = x.pool;
                    mk.winning_stake = x.winning_stake;
                    match sh.spect.markets.iter_mut().find(|v| v.k == x.k) {
                        Some(v) => *v = mk.clone(),
                        None => sh.spect.markets.push(mk.clone()),
                    }
                    send.push(mk);
                }
            }
            publish_markets(w, b, &send);
        }
        E::Settled { m, champion, tx } if *m == w.m => {
            let b = beat();
            w.publish(b, &crown_settled(champion_of(w, *champion), &tx.0));
        }
        E::CrownToVault { m, asset, vault, tx } if *m == w.m => {
            let (b, champ) = {
                let sh = w.shared.lock().unwrap();
                (sh.beat, sh.champion.or((sh.world.dir.champion < MAX_PLAYERS as u8).then_some(sh.world.dir.champion)))
            };
            w.publish(b, &crown_vault(champ.and_then(|c| champion_of(w, c)), asset, vault, &tx.0));
        }
        _ => {}
    }
}

/// The v1.1 chain listener of one world: runs until the vault Crown was reported, the match was aborted, or 10 min
/// after its `Settled` (the Crown mint is a background step of the bridge).
/// Also stops when the world was aborted (the `aborted` watch, whatever ended it) or 10 min after the match ended
/// without a `Settled` push, so no task keeps the world alive.
pub async fn listen(w: std::sync::Arc<crate::arena::ArenaWorld>, mut rx: tokio::sync::broadcast::Receiver<crate::chain::ChainEvent>) {
    use crate::chain::ChainEvent as E;
    use tokio::sync::broadcast::error::RecvError;
    const AFTER_END: std::time::Duration = std::time::Duration::from_secs(600);
    let mut settled_at: Option<tokio::time::Instant> = None;
    let mut aborted = w.aborted.subscribe();
    loop {
        if *aborted.borrow() {
            return;
        }
        {
            let sh = w.shared.lock().unwrap();
            if sh.phase == crate::arena::Phase::Ended && sh.ended_at.is_some_and(|t| t.elapsed() >= AFTER_END) {
                return;
            }
        }
        if settled_at.is_some_and(|t| t.elapsed() >= AFTER_END) {
            return;
        }
        let r = tokio::select! {
            r = rx.recv() => r,
            _ = aborted.changed() => continue,
            _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => continue,
        };
        let e = match r {
            Ok(e) => e,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return,
        };
        on_chain(&w, &e);
        match &e {
            E::Settled { m, .. } if *m == w.m => settled_at = Some(tokio::time::Instant::now()),
            E::CrownToVault { m, .. } | E::Aborted { m, .. } if *m == w.m => return,
            _ => {}
        }
    }
}

/// Publishes Markets: the primary one ([`primary_k`] over all known Markets) as `market`, the others as
/// `market_book`; the primary goes last so a v1.0 client ends on it.
fn publish_markets(w: &crate::arena::ArenaWorld, beat: u32, send: &[MarketView]) {
    let primary = primary_k(&w.shared.lock().unwrap().spect.markets);
    let (p, rest): (Vec<&MarketView>, Vec<&MarketView>) = send.iter().partition(|m| Some(m.k) == primary);
    for mk in rest.into_iter().chain(p) {
        w.publish(beat, &market(|s| w.seat_id(s), beat, mk, Some(mk.k) == primary));
    }
}

/// After a beat's frames went out: the derived actor events for the player views and the house agents' `say` lines
/// (`radio`). Synchronous and cheap: the Markets are read off the beat's critical path ([`poll_markets`]).
pub fn after_beat(w: &crate::arena::ArenaWorld, beat: u32, subs: &[Option<crate::arena::Submission>], out: &[Value]) {
    {
        let mut sh = w.shared.lock().unwrap();
        for e in out.iter().filter(|e| e["t"] == "event") {
            let Some(k) = DERIVED.iter().find(|k| e["kind"] == **k) else { continue };
            let (Some(a), b) = (e["a"].as_u64(), e["b"].as_u64().unwrap_or(NO_ACTOR as u64)) else { continue };
            if a < MAX_PLAYERS as u64 {
                sh.spect.recent.push_back((beat, k, a as u8, b as u8));
            }
        }
        while sh.spect.recent.len() > 32 {
            sh.spect.recent.pop_front();
        }
    }
    for (s, x) in subs.iter().enumerate() {
        if w.seats.get(s).map(|x| x.kind) != Some(crate::roster::Kind::House) {
            continue;
        }
        if let Some(say) = x.as_ref().and_then(|x| x.say.as_deref()) {
            w.publish(beat, &radio(beat, s, &w.seat_id(s), say));
        }
    }
}

/// How long one Markets read may take (it runs in its own task; a slower read is dropped, the next beat retries).
pub const MARKETS_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(250);

/// The Markets after a beat (spawned by the driver, never awaited): skipped when the chain knows no Markets for the
/// match (no `MarketsOpened`) or a read is still in flight; `market` / `market_book` when they changed, and again
/// every [`crate::arena::RING_BEATS`] − 1 beats so the ring always holds the odds.
pub async fn poll_markets(w: std::sync::Arc<crate::arena::ArenaWorld>, chain: std::sync::Arc<dyn crate::chain::ChainBridge>, beat: u32) {
    if !chain.markets_known(&w.m) {
        return;
    }
    {
        let mut sh = w.shared.lock().unwrap();
        if sh.spect.polling {
            return;
        }
        sh.spect.polling = true;
    }
    let r = tokio::time::timeout(MARKETS_TIMEOUT, chain.markets(&w.m)).await;
    let send: Vec<MarketView> = {
        let mut sh = w.shared.lock().unwrap();
        sh.spect.polling = false;
        let Ok(Ok(now)) = r else { return };
        let now: Vec<MarketView> = now.into_iter().filter(|m| m.status != crate::chain::markets::status::IDLE || m.pool > 0).collect();
        if now.is_empty() {
            return;
        }
        let refresh = sh.spect.market_at.is_none_or(|b| beat >= b + crate::arena::RING_BEATS - 1);
        let send: Vec<MarketView> = now.iter().filter(|m| refresh || !sh.spect.markets.contains(m)).cloned().collect();
        sh.spect.markets = now;
        if !send.is_empty() {
            sh.spect.market_at = Some(beat);
        }
        send
    };
    publish_markets(&w, beat, &send);
}
