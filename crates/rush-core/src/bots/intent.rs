//! Agent intents (Fall Rush Arena, doc `docs/arena/03-RUSH-CORE-INTENTS.md`).
//!
//! An intent is a *strategy* an agent picks for the next beat; the bot brain executes it with the same physics human
//! players use. Intents are **inputs**, like `InputCmd`: they live in [`crate::world::World::intents`], which is **not**
//! part of the canonical World bytes (so every existing vector, the 2 KB World budget and `World::hash` are unchanged).
//! Whoever steps the world sets the intents before stepping: the arena gateway each beat, the program from its intent
//! records after `load_from`, a replay from the decision log. `AUTO` (0) takes exactly the pre-Arena bot code path.

use crate::mapblob::mode;
use crate::world::{World, MAX_PLAYERS};

/// Intent codes (wire format: 2 bytes `[code, arg as u8]`). Frozen at Arena kickoff.
pub mod code {
    pub const AUTO: u8 = 0;
    // Race
    pub const TAKE_ROUTE: u8 = 1; // arg: 0 fast, 1 safe, 2 left, 3 right
    pub const DRAFT: u8 = 2; // arg: rival slot
    pub const BLOCK: u8 = 3; // arg: rival slot
    pub const PATIENT: u8 = 4;
    pub const ALL_IN: u8 = 5;
    // Survival
    pub const SPIRAL: u8 = 10; // arg: 0 left, 1 right
    pub const RUSH_CHECKPOINT: u8 = 11;
    pub const STEADY_CLIMB: u8 = 12;
    pub const KNOCK_DOWN: u8 = 13; // arg: rival slot
    // Skill
    pub const CAMP_FOUNTAIN: u8 = 20;
    pub const HUNT_STAR: u8 = 21; // arg: 0 golden, 1 nearest, 2 far side
    pub const ROB: u8 = 22; // arg: rival slot
    pub const TURNTABLE_HOLD: u8 = 23;
    // Final (Lid Flip)
    pub const GO_REGION: u8 = 30; // arg: 0 N, 1 NE, 2 E, 3 SE, 4 S, 5 SW, 6 W, 7 NW, 8 CENTER
    pub const HOLD_GROUND: u8 = 31;
    pub const HUNT: u8 = 32; // arg: rival slot
    pub const TAKE_SHELF: u8 = 33; // arg: 0 upper, 1 lower
    pub const BAIT: u8 = 34; // arg: rival slot
}

/// Regions for [`code::GO_REGION`]: unit direction ×1000 in world X/Z (N = +Z, E = +X).
pub const REGION_DIRS: [(i32, i32); 9] = [(0, 1000), (707, 707), (1000, 0), (707, -707), (0, -1000), (-707, -707), (-1000, 0), (-707, 707), (0, 0)];

/// One seat's intent for the current beat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Intent {
    pub code: u8,
    pub arg: i8,
}

impl Intent {
    pub const AUTO: Intent = Intent { code: code::AUTO, arg: -1 };
    #[inline]
    pub const fn new(code: u8, arg: i8) -> Intent {
        Intent { code, arg }
    }
    #[inline]
    pub const fn is_auto(&self) -> bool {
        self.code == code::AUTO
    }
    pub fn to_bytes(&self) -> [u8; 2] {
        [self.code, self.arg as u8]
    }
    pub fn from_bytes(b: [u8; 2]) -> Intent {
        Intent { code: b[0], arg: b[1] as i8 }
    }
}

/// The round mode an intent belongs to (`None` for AUTO, valid everywhere).
pub const fn intent_mode(c: u8) -> Option<u8> {
    match c {
        1..=5 => Some(mode::RACE),
        10..=13 => Some(mode::SURVIVAL),
        20..=23 => Some(mode::SKILL),
        30..=34 => Some(mode::FINAL),
        _ => None,
    }
}

/// Does `c` take a rival slot as its argument?
pub const fn targets_rival(c: u8) -> bool {
    matches!(c, code::DRAFT | code::BLOCK | code::KNOCK_DOWN | code::ROB | code::HUNT | code::BAIT)
}

/// Is `i` a legal intent for `slot` now (mode matches, argument in range, rival active and not itself)?
pub fn intent_valid(w: &World, slot: usize, i: Intent) -> bool {
    if i.is_auto() {
        return true;
    }
    let Some(m) = intent_mode(i.code) else { return false };
    if w.round.mode != m || slot >= MAX_PLAYERS {
        return false;
    }
    if targets_rival(i.code) {
        let t = i.arg;
        return t >= 0 && (t as usize) < MAX_PLAYERS && t as usize != slot && w.players[t as usize].active();
    }
    match i.code {
        code::TAKE_ROUTE => (0..=3).contains(&i.arg),
        code::SPIRAL | code::TAKE_SHELF => (0..=1).contains(&i.arg),
        code::HUNT_STAR => (0..=2).contains(&i.arg),
        code::GO_REGION => (0..=8).contains(&i.arg),
        _ => true,
    }
}

/// Sets a seat's intent if valid (else AUTO). Returns whether the requested intent was accepted.
pub fn set_intent(w: &mut World, slot: usize, i: Intent) -> bool {
    if slot >= MAX_PLAYERS {
        return false;
    }
    let ok = intent_valid(w, slot, i);
    w.intents[slot] = if ok { i } else { Intent::AUTO };
    ok
}

/// Clears every seat's intent to AUTO (call at round changes).
pub fn clear_intents(w: &mut World) {
    w.intents = [Intent::AUTO; MAX_PLAYERS];
}

/// Text names (host side: gateway, harness, docs). Index = code.
pub fn name(c: u8) -> &'static str {
    match c {
        code::AUTO => "auto",
        code::TAKE_ROUTE => "take_route",
        code::DRAFT => "draft",
        code::BLOCK => "block",
        code::PATIENT => "patient",
        code::ALL_IN => "all_in",
        code::SPIRAL => "spiral",
        code::RUSH_CHECKPOINT => "rush_checkpoint",
        code::STEADY_CLIMB => "steady_climb",
        code::KNOCK_DOWN => "knock_down",
        code::CAMP_FOUNTAIN => "camp_fountain",
        code::HUNT_STAR => "hunt_star",
        code::ROB => "rob",
        code::TURNTABLE_HOLD => "turntable_hold",
        code::GO_REGION => "go_region",
        code::HOLD_GROUND => "hold_ground",
        code::HUNT => "hunt",
        code::TAKE_SHELF => "take_shelf",
        code::BAIT => "bait",
        _ => "unknown",
    }
}

/// Code from a text name (`None` if unknown).
pub fn from_name(s: &str) -> Option<u8> {
    let mut c = 0u8;
    while c < 40 {
        if name(c) == s && name(c) != "unknown" {
            return Some(c);
        }
        c += 1;
    }
    None
}

// ------------------------------------------------------------------ agent seats and the Rush League (doc 03 §4)

/// Rush League round targets for `agents` agent seats: 6 → [5, 4, 3, 1] (each round drops one agent, the Final crowns
/// one). Fewer agents shorten the ladder (never below 1).
pub fn league_targets(agents: u8) -> [u8; 4] {
    let n = agents.clamp(2, MAX_PLAYERS as u8);
    [(n - 1).max(1), n.saturating_sub(2).max(1), n.saturating_sub(3).clamp(1, 3), 1]
}

/// Makes `slot` an agent seat: a bot (`pf::BOT`) at tier GOOD with the `sf::AGENT` flag and an AUTO intent. Call
/// before the round begins (the flag survives `rules::begin_round`).
pub fn make_agent_seat(w: &mut World, map: &crate::mapblob::MapView, slot: usize) {
    if slot >= MAX_PLAYERS {
        return;
    }
    w.add_player(map, slot, true);
    w.players[slot].bot.tier = crate::bots::tier::GOOD;
    w.players[slot].r.flags |= crate::rules::sf::AGENT;
    w.intents[slot] = Intent::AUTO;
}

/// Sets the Rush League: `sf::AGENT` on exactly the slots in `agent_mask`, and (when a director match is running) the
/// round targets: the normal ladder when every roster seat is an agent, else the League ladder. `agent_mask == 0`
/// turns the League off (classic rules).
pub fn set_league(w: &mut World, agent_mask: u16) {
    let mut n = 0u8;
    let mut i = 0;
    while i < MAX_PLAYERS {
        let on = (agent_mask >> i) & 1 == 1;
        w.players[i].r.set(crate::rules::sf::AGENT, on);
        if on {
            n += 1;
        }
        i += 1;
    }
    if n > 0 && w.dir.phase >= crate::rules::director::phase::ROSTER_LOCKED {
        // D-A1-1: an all-agent roster (the Arena default) plays the normal ladder (12 → 8, 5, 3, 1); a roster that
        // mixes agents and bots plays the League ladder over the agents (6 → 5, 4, 3, 1).
        let all = w.dir.roster & !agent_mask == 0;
        let size = w.dir.roster.count_ones() as i32;
        w.dir.targets = if all { crate::rules::targets::round_targets(size).unwrap_or(league_targets(n)) } else { league_targets(n) };
    }
}

// ------------------------------------------------------------------ segment beats (doc 03 §5, doc 17 §5)

/// Longest beat of the current round, in ticks at the world rate: Race / Survival 4 s, Skill 8 s, Final 2 s (= 120 /
/// 240 / 60 ticks at 30 Hz). The program checks `advance_beat(ticks)` against this.
pub fn beat_max_ticks(w: &World) -> u32 {
    let s = match w.round.mode {
        mode::SKILL => 8,
        mode::FINAL => 2,
        _ => 4,
    };
    s * w.rate.max(1) as u32
}

/// What a beat started from (taken with [`BeatMark::at`] when the beat's intents are applied).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BeatMark {
    pub tick: u32,
    pub phase: u8,
    /// Survival: each slot's spiral floor (`BotState::section`) at the start.
    pub floor: [u8; MAX_PLAYERS],
    /// Skill: the star wave index at the start (−1 before the first).
    pub wave: i32,
}

/// The star wave index (bursts) at `tick`, −1 with no star field or before the first wave.
fn star_wave(w: &World, map: &crate::mapblob::MapView, tick: u32) -> i32 {
    let hz = w.hazards(map);
    if hz.count(crate::hazards::defs::HazardType::StarPickup) == 0 {
        return -1;
    }
    let f = hz.star_field(0);
    let t30 = crate::hazards::t30(w.t60(tick));
    if t30 < 0 || f.wave_every_ticks <= 0 {
        return -1;
    }
    (t30 / f.wave_every_ticks as i64).min(i32::MAX as i64) as i32
}

impl BeatMark {
    pub fn at(w: &World, map: &crate::mapblob::MapView) -> BeatMark {
        let mut m = BeatMark { tick: w.tick, phase: w.round.phase, wave: -1, ..Default::default() };
        let mut i = 0;
        while i < MAX_PLAYERS {
            m.floor[i] = w.players[i].bot.section;
            i += 1;
        }
        if w.round.mode == mode::SKILL {
            m.wave = star_wave(w, map, w.tick);
        }
        m
    }
}

/// Should the beat that started at `m` end after the last stepped tick (`w.tick`)? The first of:
/// - the round phase changed (e.g. the round ended), or [`beat_max_ticks`] have passed;
/// - Race: a counting slot (an agent in the League, else anyone) reached a checkpoint (a route fork: sections are
///   checkpoints) during the beat;
/// - Survival: a counting slot's spiral floor changed;
/// - Skill: a new star burst (wave) began;
/// - Final: only the fixed 2 s.
///
/// Pure function of the World (and the map); the gateway previews with it and the program bounds `ticks` with
/// [`beat_max_ticks`]. Not called inside `step()`.
pub fn beat_boundary(w: &World, map: &crate::mapblob::MapView, m: &BeatMark) -> bool {
    if w.round.phase != m.phase || w.tick.wrapping_sub(m.tick) >= beat_max_ticks(w) {
        return true;
    }
    if w.round.phase != crate::rules::phase::RUSH {
        return false;
    }
    let lg = crate::rules::league(w);
    match w.round.mode {
        mode::RACE | mode::SURVIVAL => {
            let mut i = 0;
            while i < MAX_PLAYERS {
                let p = &w.players[i];
                if p.active() && p.r.has(crate::rules::sf::IN) && crate::rules::counts(w, lg, i) {
                    let hit = if w.round.mode == mode::RACE {
                        p.r.checkpoint_tick > m.tick
                    } else {
                        p.bot.section != m.floor[i] && p.is_bot()
                    };
                    if hit {
                        return true;
                    }
                }
                i += 1;
            }
            false
        }
        mode::SKILL => star_wave(w, map, w.tick) != m.wave,
        _ => false,
    }
}

// ------------------------------------------------------------------ intent vectors (`intents_v1.bin`, doc 03 §6)

/// The intents of each mode a vector schedule draws from (with their argument ranges; −2 = a rival slot).
const SCHED: [(u8, i8, i8); 18] = [
    (code::TAKE_ROUTE, 0, 3),
    (code::DRAFT, -2, -2),
    (code::BLOCK, -2, -2),
    (code::PATIENT, -1, -1),
    (code::ALL_IN, -1, -1),
    (code::SPIRAL, 0, 1),
    (code::RUSH_CHECKPOINT, -1, -1),
    (code::STEADY_CLIMB, -1, -1),
    (code::KNOCK_DOWN, -2, -2),
    (code::CAMP_FOUNTAIN, -1, -1),
    (code::HUNT_STAR, 0, 2),
    (code::ROB, -2, -2),
    (code::TURNTABLE_HOLD, -1, -1),
    (code::GO_REGION, 0, 8),
    (code::HOLD_GROUND, -1, -1),
    (code::HUNT, -2, -2),
    (code::TAKE_SHELF, 0, 1),
    (code::BAIT, -2, -2),
];

/// Agent seats in an intent vector case (slots 0..AGENTS); the rest are plain bots.
pub const VEC_AGENTS: usize = 6;
/// Ticks one intent vector case runs (at 30 Hz).
pub const VEC_TICKS: u32 = 240;

/// A random intent of the world's round mode for `slot` (1 in 6 AUTO), from the case stream.
pub fn random_intent(w: &World, slot: usize, r: &mut crate::vectors::Rng) -> Intent {
    if r.range(0, 5) == 0 {
        return Intent::AUTO;
    }
    let m = w.round.mode;
    let mut pool = [0usize; 18];
    let mut n = 0;
    let mut k = 0;
    while k < SCHED.len() {
        if intent_mode(SCHED[k].0) == Some(m) {
            pool[n] = k;
            n += 1;
        }
        k += 1;
    }
    if n == 0 {
        return Intent::AUTO;
    }
    let (c, lo, hi) = SCHED[pool[r.range(0, n as i64 - 1) as usize]];
    let arg = if lo == -2 {
        let mut t = r.range(0, MAX_PLAYERS as i64 - 2) as usize;
        if t >= slot {
            t += 1;
        }
        t as i8
    } else if lo < 0 {
        -1
    } else {
        r.range(lo as i64, hi as i64) as i8
    };
    Intent::new(c, arg)
}

/// Intent vector case `i` on `map`: a seeded League round at 30 Hz with [`VEC_AGENTS`] agent seats and bots in the
/// other slots, beats cut by [`beat_boundary`], a random intent schedule per beat (some invalid on purpose: they fall
/// back to AUTO), [`VEC_TICKS`] ticks. Skill cases start 10–50 s, Final 0–30 s into hazard time. Writes
/// the beat count, the schedule digest, the round state and the World hash.
pub fn intents_case_with<'m>(w: &mut World, sc: &mut crate::collide::Scene<'m>, map: &crate::mapblob::MapView<'m>, seed: u64, i: u32, out: &mut [u8]) -> usize {
    intents_case_impl(w, sc, map, seed, i, out, false)
}

/// [`intents_case_with`]; `auto_only` draws the same schedule but applies AUTO (tests: the intents must matter).
pub fn intents_case_impl<'m>(w: &mut World, sc: &mut crate::collide::Scene<'m>, map: &crate::mapblob::MapView<'m>, seed: u64, i: u32, out: &mut [u8], auto_only: bool) -> usize {
    use crate::world::{step_with, NoHasher, StepEvents};
    let mut r = crate::vectors::Rng(seed ^ 0x1A7E_0000 ^ (i as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    r.next();
    w.reset(map, 30);
    w.hazard_seed = r.next();
    w.variant = (r.range(0, 1) as u8) % map.variants().max(1);
    let mut s = 0;
    while s < MAX_PLAYERS {
        if s < VEC_AGENTS {
            make_agent_seat(w, map, s);
        } else {
            w.add_player(map, s, true);
        }
        s += 1;
    }
    let mut ev = StepEvents::default();
    crate::rules::begin_round(w, map, 0, (VEC_AGENTS - 1) as u8, (1u16 << MAX_PLAYERS) - 1, 0, 0, &mut ev);
    if w.round.mode == mode::SKILL || w.round.mode == mode::FINAL {
        // Skill: 10–50 s in (golden stars live, carried stars to steal); Final: 0–30 s
        let off = if w.round.mode == mode::SKILL { r.range(300, 1500) } else { r.range(0, 900) } as u32;
        w.round_start = w.round_start.wrapping_sub(off);
    }
    let params = crate::config::MovementParams::default();
    let mut sched = crate::vectors::Fnv::default();
    let (mut ticks, mut beats) = (0u32, 0u8);
    while ticks < VEC_TICKS {
        // a beat: intents for the agents (validated; invalid → AUTO), then step until the boundary
        let mut s = 0;
        while s < VEC_AGENTS {
            let it = random_intent(w, s, &mut r);
            set_intent(w, s, if auto_only { Intent::AUTO } else { it });
            sched.bytes(&w.intents[s].to_bytes());
            s += 1;
        }
        let m = BeatMark::at(w, map);
        beats = beats.wrapping_add(1);
        loop {
            ev.n = 0;
            step_with(w, &[None; MAX_PLAYERS], map, &params, &mut NoHasher, &mut ev, sc);
            ticks += 1;
            if ticks >= VEC_TICKS || beat_boundary(w, map, &m) {
                break;
            }
        }
    }
    let mut wr = crate::vectors::W { b: out, n: 0 };
    wr.u8(w.round.mode);
    wr.u8(beats);
    wr.i64(sched.0 as i64);
    wr.u8(w.round.phase);
    wr.u8(w.round.qualified_count);
    wr.u8(w.round.finished_count);
    let mut s = 0;
    while s < MAX_PLAYERS {
        wr.u8(w.players[s].r.flags);
        s += 1;
    }
    wr.i64(w.hash() as i64);
    wr.n
}

/// [`intents_case_with`] on a fresh `Scene` (native / WASM).
pub fn intents_case(w: &mut World, map_bytes: &[u8], seed: u64, i: u32, out: &mut [u8]) -> usize {
    let map = match crate::mapblob::MapView::new(map_bytes) {
        Ok(m) => m,
        Err(_) => return 0,
    };
    let mut sc = crate::collide::Scene::new(map);
    intents_case_with(w, &mut sc, &map, seed, i, out)
}
