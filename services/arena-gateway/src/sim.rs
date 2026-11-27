//! The chain-exact local engine: the gateway's preview and the mock chain both step through this, exactly as the
//! program does (`programs/fall_rush/src/sim.rs` `start_sim` / `tick_inner`, `rush-core-wasm` `rc_step_chain`).
//!
//! Rules (A1 measurements, `docs/proof/A2-gateway.md` §2):
//! - every tick = the director's map load at part 0 (`needs_map` → `load_round`), then `world::step_slice` from part 0
//!   until it returns 0, a fresh `Scene` per call (the program's one-execution-per-call shape). Never `world::step`:
//!   it diverges from `step_slice` at the first work-budget cap (≈ tick 400 of round 1);
//! - a real SHA-256 [`Hasher`]: the director hashes the transcript, the deal, bot tiers and hazard seeds with it;
//! - intents are inputs beside the World: the beat's 2-byte records are set raw into `w.intents` before **every**
//!   tick, and again after any reload from chain bytes (`load_from` leaves them untouched).
//!
//! The beat rule is the program's (`docs/arena/interfaces/program-gated.md` v1.1 §4–6, G-1): the whole match is cut into
//! beats. At a gate the program takes `BeatMark::at`, sets `cur_intents` (a live seat's revealed intent if
//! `intent_valid` against the gate World, else AUTO; `live = agent_mask & dir.alive & simulates` in RUSH, else none)
//! and runs ticks until a completed tick where `beat_boundary` holds. [`Sim::gate`] and [`Sim::run_beat`] are that.

use rush_core::bots::intent::{self, BeatMark, Intent};
use rush_core::collide::Scene;
use rush_core::config::MovementParams;
use rush_core::mapblob::{mode, MapView};
use rush_core::rules::{self, director};
use rush_core::world::{self, Hasher, StepEvents, World, MAX_PLAYERS, WORLD_MAX_BYTES};
use std::sync::Arc;

/// Slice budget used for stepping. Any budget gives the same World (proven by `split-check --intents`); 6000 keeps
/// the call count per tick low.
pub const SLICE_BUDGET: u32 = 6000;
/// Safety cap on one beat (`beat_boundary` ends every beat within `beat_max_ticks` ≤ 240).
pub const BEAT_TICK_CAP: u32 = 30 * 60;

pub struct Sha;
impl Hasher for Sha {
    fn sha256(&mut self, parts: &[&[u8]]) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        for p in parts {
            h.update(p);
        }
        h.finalize().into()
    }
}

/// The map blobs: deal ids 0..=3 (Capsule Run, Goo Tower, Star Fountain, Lid Flip) and the lobby (254).
pub struct MapSet {
    maps: Vec<(u8, Vec<u8>)>,
    lobby: Vec<u8>,
}

impl MapSet {
    pub fn load(dir: &std::path::Path) -> std::io::Result<MapSet> {
        let mut maps = Vec::new();
        let mut lobby = Vec::new();
        let mut paths: Vec<_> = std::fs::read_dir(dir)?.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.extension().is_some_and(|x| x == "mapblob") {
                let b = std::fs::read(&p)?;
                let v = MapView::new(&b).map_err(|_| std::io::Error::other(format!("bad map blob {}", p.display())))?;
                if v.mode() as u8 == mode::LOBBY {
                    lobby = b.clone();
                }
                maps.push((v.map_id(), b));
            }
        }
        if lobby.is_empty() {
            return Err(std::io::Error::other("no lobby map blob"));
        }
        Ok(MapSet { maps, lobby })
    }
    pub fn lobby(&self) -> &[u8] {
        &self.lobby
    }
    pub fn by_id(&self, id: u8) -> Option<&[u8]> {
        if id == rush_core::deal::LOBBY {
            return Some(&self.lobby);
        }
        self.maps.iter().find(|(x, _)| *x == id).map(|(_, b)| b.as_slice())
    }
}

/// The map the program steps this World on (`tick_inner`'s `map_slot`): the round map once a round is loaded, else
/// the lobby.
pub fn map_id_of(w: &World) -> u8 {
    if w.round_index >= 1 {
        w.map_key
    } else {
        rush_core::deal::LOBBY
    }
}

/// What one tick produced (for frames and events).
#[derive(Default, Clone, Copy)]
pub struct TickOut {
    pub events: StepEvents,
    pub map_loaded: Option<u8>,
}

/// How a match is set up (program-gated.md §6.1, the gated `start_sim`): `World::new` + `reset` on the lobby at the
/// movement rate, every slot a bot with roster id `"bot:<slot>"` (agent seats are bot seats), `start_match(vrf_seed,
/// 12)`, agent slots tier GOOD, then `set_league(agent_mask)`. Humans (Ghost Duels) are not supported here yet.
#[derive(Clone, Copy, Debug)]
pub struct MatchSetup {
    pub seed: [u8; 32],
    pub agent_mask: u16,
    /// `rounds: final_only`: the Final through `director::start_final` with these slots alive (every other slot
    /// eliminated in round 3), as the live program's `start_final` does; on chain the gated `start_final(slots: [u8; 3])` of program-gated.md
    /// v1.1 (bridge-api v1.2 §2.0: the 3 set bits, ascending). `None` = the full match.
    pub final_alive: Option<u16>,
}

impl MatchSetup {
    pub fn full(seed: [u8; 32], agent_mask: u16) -> MatchSetup {
        MatchSetup { seed, agent_mask, final_alive: None }
    }
}

/// Everything a beat may change in a [`Sim`] (review G2: a failed beat attempt is rolled back before a retry).
#[derive(Clone)]
pub struct Snapshot {
    w: World,
    records: [[u8; 2]; MAX_PLAYERS],
    drops: Vec<u8>,
    drop_cut: usize,
    ingest_tick: Option<u32>,
}

/// One match world, stepped the chain's way.
pub struct Sim {
    pub w: World,
    maps: Arc<MapSet>,
    params: MovementParams,
    /// The 2-byte intent records in force (set raw before every tick).
    pub records: [[u8; 2]; MAX_PLAYERS],
    /// Chaos Drops bought for this match, in `DropQueue` order (kinds), and the beat's cut (program-gated.md G-5:
    /// purchases up to `drop_cut` enter at the beat's first tick only).
    pub drops: Vec<u8>,
    pub drop_cut: usize,
    ingest_tick: Option<u32>,
}

impl Sim {
    pub fn new_match(maps: Arc<MapSet>, s: MatchSetup) -> Sim {
        let lm = MapView::new(maps.lobby()).expect("lobby validated at load");
        let rate = rush_core::config_data::MOVEMENT_V4.tick_rate_hz as u32;
        let mut w = World::new(&lm, rate);
        w.reset(&lm, rate);
        let mut h = Sha;
        let ids: Vec<String> = (0..MAX_PLAYERS).map(|s| format!("bot:{s}")).collect();
        let e: Vec<rush_core::transcript::RosterEntry> = (0..MAX_PLAYERS).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
        let rh = rush_core::transcript::roster_hash(&mut h, &e);
        match s.final_alive {
            None => director::start_match(&mut w, &lm, &s.seed, MAX_PLAYERS as u8, &rh, &mut h),
            Some(alive) => director::start_final(&mut w, &lm, &s.seed, MAX_PLAYERS as u8, &rh, alive, &[0; MAX_PLAYERS], &mut h),
        }
        for slot in 0..MAX_PLAYERS {
            if s.agent_mask >> slot & 1 == 1 {
                w.players[slot].bot.tier = rush_core::bots::tier::GOOD;
            }
        }
        intent::set_league(&mut w, s.agent_mask);
        Sim { w, maps, params: MovementParams::default(), records: [Intent::AUTO.to_bytes(); MAX_PLAYERS], drops: Vec::new(), drop_cut: 0, ingest_tick: None }
    }

    /// Every map this World can step on or load is in the set (a World from the bridge is untrusted input: an unknown
    /// `map_key` or deal id must be refused, not panic at the next tick).
    pub fn maps_ok(maps: &MapSet, w: &World) -> bool {
        maps.by_id(map_id_of(w)).is_some() && w.dir.deal.maps.iter().all(|&id| maps.by_id(id).is_some())
    }

    /// A World from chain bytes (reload / restart). The intent records must be set again by the caller.
    pub fn from_bytes(maps: Arc<MapSet>, bytes: &[u8]) -> Option<Sim> {
        let w = World::from_bytes(bytes)?;
        if !Sim::maps_ok(&maps, &w) {
            return None;
        }
        Some(Sim { w, maps, params: MovementParams::default(), records: [Intent::AUTO.to_bytes(); MAX_PLAYERS], drops: Vec::new(), drop_cut: 0, ingest_tick: None })
    }

    /// P0 path: the chain wins. Replace the World with the chain's bytes; the intent records are kept and re-applied.
    pub fn reload(&mut self, bytes: &[u8]) -> bool {
        let mut w = self.w;
        if !w.load_from(bytes) || !Sim::maps_ok(&self.maps, &w) {
            return false;
        }
        self.w = w;
        self.apply_records();
        true
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot { w: self.w, records: self.records, drops: self.drops.clone(), drop_cut: self.drop_cut, ingest_tick: self.ingest_tick }
    }
    pub fn restore(&mut self, s: Snapshot) {
        self.w = s.w;
        self.records = s.records;
        self.drops = s.drops;
        self.drop_cut = s.drop_cut;
        self.ingest_tick = s.ingest_tick;
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![0u8; WORLD_MAX_BYTES + 512];
        let n = self.w.to_bytes(&mut b);
        b.truncate(n);
        b
    }
    pub fn hash(&self) -> u64 {
        self.w.hash()
    }
    pub fn maps(&self) -> &Arc<MapSet> {
        &self.maps
    }

    pub fn in_rush(&self) -> bool {
        self.w.round.phase == rules::phase::RUSH
    }
    pub fn done(&self) -> bool {
        self.w.dir.phase >= director::phase::DONE
    }

    /// Validates an intent for `slot` against the World as it is now (call at the beat start); invalid → AUTO.
    pub fn validate(&self, slot: usize, i: Intent) -> Intent {
        if intent::intent_valid(&self.w, slot, i) {
            i
        } else {
            Intent::AUTO
        }
    }

    fn apply_records(&mut self) {
        for s in 0..MAX_PLAYERS {
            self.w.intents[s] = Intent::from_bytes(self.records[s]);
        }
    }

    /// Sets the beat's records (raw) and applies them.
    pub fn set_records(&mut self, r: [[u8; 2]; MAX_PLAYERS]) {
        self.records = r;
        self.apply_records();
    }

    /// One whole tick exactly as the chain steps it.
    pub fn tick(&mut self) -> TickOut {
        let maps = self.maps.clone();
        let mut out = TickOut::default();
        let mut h = Sha;
        if let Some(id) = director::needs_map(&self.w) {
            let b = maps.by_id(id).expect("deal map present in ARENA_MAPS_DIR");
            let v = MapView::new(b).expect("validated");
            director::load_round(&mut self.w, &v, &mut h);
            out.map_loaded = Some(id);
        }
        if self.ingest_tick == Some(self.w.tick) {
            self.ingest_tick = None;
            self.ingest_drops();
        }
        self.apply_records();
        let b = maps.by_id(map_id_of(&self.w)).expect("current map present");
        let v = MapView::new(b).expect("validated");
        let mut from = 0u8;
        // every call steps ≥ 1 player or finishes the tick: ≤ MAX_PLAYERS + 1 calls
        for _ in 0..=MAX_PLAYERS + 1 {
            let mut sc = Scene::new(v);
            let mut ev = StepEvents::default();
            from = world::step_slice(&mut self.w, &[None; MAX_PLAYERS], &v, &self.params, &mut h, &mut ev, &mut sc, from, SLICE_BUDGET);
            for e in ev.as_slice() {
                out.events.push(*e);
            }
            out.events.capped = out.events.capped.saturating_add(ev.capped);
            if from == 0 {
                break;
            }
        }
        out
    }

    /// The program's `ingest_drops` (`programs/fall_rush/src/sim.rs`) limited to the beat's cut: purchases not yet in
    /// `World::drop_queue`, in order, each with `arg_for(hazard_seed, index, kind)` and trigger = tick + 1 + TELEGRAPH.
    fn ingest_drops(&mut self) {
        use rush_core::drops;
        let have = drops::queued(&self.w.drop_queue);
        let trigger = self.w.tick.wrapping_add(1).wrapping_add(drops::TELEGRAPH);
        let mut i = have;
        while i < self.drop_cut.min(self.drops.len()) {
            let k = self.drops[i];
            let arg = drops::arg_for(self.w.hazard_seed, i as u8, k);
            if !drops::enqueue(&mut self.w.drop_queue, k, arg, trigger) {
                break;
            }
            i += 1;
        }
    }

    /// The beat mark at the beat start (current map).
    pub fn mark(&self) -> BeatMark {
        let b = self.maps.by_id(map_id_of(&self.w)).expect("current map present");
        BeatMark::at(&self.w, &MapView::new(b).expect("validated"))
    }
    pub fn boundary(&self, m: &BeatMark) -> bool {
        let b = self.maps.by_id(map_id_of(&self.w)).expect("current map present");
        intent::beat_boundary(&self.w, &MapView::new(b).expect("validated"), m)
    }
    pub fn beat_max(&self) -> u32 {
        intent::beat_max_ticks(&self.w)
    }

    /// Agent seats in play now (`live` of `advance_beat`): in RUSH, `agent_mask & dir.alive & simulates`; else 0.
    pub fn live_mask(&self, agent_mask: u16) -> u16 {
        if !self.in_rush() {
            return 0;
        }
        let mut m = 0u16;
        for s in 0..MAX_PLAYERS {
            if agent_mask >> s & 1 == 1 && self.w.dir.alive >> s & 1 == 1 && rules::simulates(&self.w, s) {
                m |= 1 << s;
            }
        }
        m
    }

    /// `elig_mask`: agent seats still in the match (may commit).
    pub fn elig_mask(&self, agent_mask: u16) -> u16 {
        agent_mask & self.w.dir.alive
    }

    /// The program's `advance_beat` intent rule on the gate World: `cur_intents` and `auto_mask` from the revealed
    /// intents (`None` = not revealed).
    pub fn gate(&self, agent_mask: u16, revealed: &[Option<Intent>; MAX_PLAYERS]) -> ([[u8; 2]; MAX_PLAYERS], u16) {
        let live = self.live_mask(agent_mask);
        let mut cur = [Intent::AUTO.to_bytes(); MAX_PLAYERS];
        let mut auto = 0u16;
        for s in 0..MAX_PLAYERS {
            if live >> s & 1 == 0 {
                continue;
            }
            match revealed[s] {
                Some(i) if intent::intent_valid(&self.w, s, i) => cur[s] = i.to_bytes(),
                _ => auto |= 1 << s,
            }
        }
        (cur, auto)
    }

    /// Runs one beat from the gate: `BeatMark` now, then ticks until a completed tick where `beat_boundary` holds
    /// **or the director reached DONE** (program-gated.md v1.1 §4 / §6.2: "the World at the last gate is the World at
    /// DONE"). `f` sees every tick. Set the beat's records first ([`Sim::set_records`]). Returns the ticks run.
    pub fn run_beat(&mut self, f: impl FnMut(&Sim, &TickOut)) -> u32 {
        self.run_beat_opts(true, f)
    }

    /// [`Sim::run_beat`] with the DONE rule selectable: `stop_at_done = false` is v1's rule (step on to
    /// `beat_boundary` after DONE), kept only for comparisons.
    pub fn run_beat_opts(&mut self, stop_at_done: bool, mut f: impl FnMut(&Sim, &TickOut)) -> u32 {
        let m = self.mark();
        self.ingest_tick = Some(self.w.tick);
        let mut n = 0;
        while n < BEAT_TICK_CAP {
            let o = self.tick();
            n += 1;
            f(self, &o);
            if self.boundary(&m) || (stop_at_done && self.done()) {
                break;
            }
        }
        n
    }
}
