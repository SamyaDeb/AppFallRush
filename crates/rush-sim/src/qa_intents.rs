//! `rush-sim qa --intents [--runs N] [--maps <dir>] [--json]` (Arena W1, doc 03 §6.3): behaviour QA for every intent.
//!
//! Per deal map (Race, Survival, Skill, Final) and per seed: a Rush League round at 30 Hz with 6 agent seats
//! (slots 0..5, GOOD, `sf::AGENT`) and 6 plain bots (6..11). The **control** arm runs every agent on AUTO; each
//! **intent** arm gives slots 0..2 the intent for the whole round (rival-targeting intents aim at slots 3..5, which stay
//! AUTO) on the same seed. The table compares the arm's mean metrics with the control's.
//!
//! Metrics per arm, means over runs and over the intent slots (0..2) unless marked "rival" (slots 3..5):
//! `time_s` (race: finish time, unfinished = the round length; survival: escape time, not escaped = round length;
//! skill / final: time in play), `hits` (hazard knocks), `falls`, `qual` (qualified share), `score` (skill stars),
//! `height_m` (survival max height), `r_hits` / `r_falls` / `r_score` / `r_qual` (the rivals), `stall` (agents that
//! moved < 0.5 m for 10 s while in play, summed), `bots_qualified` (must stay 0: League rule), `timeouts` (rounds
//! that hit the 400 s cap: soft-lock check).

// Fixed slot loops index several parallel arrays (as in qa.rs).
#![allow(clippy::needless_range_loop)]

use rush_core::bots::intent::{code as ic, set_intent, Intent};
use rush_core::config::MovementParams;
use rush_core::mapblob::{mode, MapView};
use rush_core::rules::{self, sf};
use rush_core::world::{self, StepEvents, World, MAX_PLAYERS};
use serde_json::json;

pub const AGENTS: usize = 6;
pub const ARM_SLOTS: usize = 3;

/// The arms per round mode: (label, intent code, arg; −2 = the rival slot 3..5 of the arm slot).
pub fn arms(m: u8) -> Vec<(String, u8, i8)> {
    let mut v: Vec<(String, u8, i8)> = vec![("auto".into(), ic::AUTO, -1)];
    let mut add = |l: &str, c: u8, a: i8| v.push((l.to_string(), c, a));
    match m {
        mode::RACE => {
            add("take_route:fast", ic::TAKE_ROUTE, 0);
            add("take_route:safe", ic::TAKE_ROUTE, 1);
            add("take_route:left", ic::TAKE_ROUTE, 2);
            add("take_route:right", ic::TAKE_ROUTE, 3);
            add("draft", ic::DRAFT, -2);
            add("block", ic::BLOCK, -2);
            add("patient", ic::PATIENT, -1);
            add("all_in", ic::ALL_IN, -1);
        }
        mode::SURVIVAL => {
            add("spiral:left", ic::SPIRAL, 0);
            add("spiral:right", ic::SPIRAL, 1);
            add("rush_checkpoint", ic::RUSH_CHECKPOINT, -1);
            add("steady_climb", ic::STEADY_CLIMB, -1);
            add("knock_down", ic::KNOCK_DOWN, -2);
        }
        mode::SKILL => {
            add("camp_fountain", ic::CAMP_FOUNTAIN, -1);
            add("hunt_star:golden", ic::HUNT_STAR, 0);
            add("hunt_star:nearest", ic::HUNT_STAR, 1);
            add("hunt_star:far", ic::HUNT_STAR, 2);
            add("rob", ic::ROB, -2);
            add("turntable_hold", ic::TURNTABLE_HOLD, -1);
        }
        _ => {
            add("go_region:NE", ic::GO_REGION, 1);
            add("go_region:CENTER", ic::GO_REGION, 8);
            add("hold_ground", ic::HOLD_GROUND, -1);
            add("hunt", ic::HUNT, -2);
            add("bait", ic::BAIT, -2);
            add("take_shelf:upper", ic::TAKE_SHELF, 0);
            add("take_shelf:lower", ic::TAKE_SHELF, 1);
        }
    }
    v
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Run {
    pub time_s: f64,
    pub hits: f64,
    pub falls: f64,
    pub qual: f64,
    pub score: f64,
    pub height_m: f64,
    pub r_hits: f64,
    pub r_falls: f64,
    pub r_score: f64,
    pub r_qual: f64,
    /// Mean distance (m) from each intent slot to its rival (slot + 3) while both are in play.
    pub r_dist: f64,
    pub stall: u32,
    pub bots_qualified: u32,
    pub timeout: bool,
}

/// Round length cap (s) and the qualify target of a League round per mode (6 agents: 5 → 4 → 3 → 1).
fn target_for(m: u8) -> u8 {
    match m {
        mode::RACE => 5,
        mode::SURVIVAL => 4,
        mode::SKILL => 3,
        _ => 1,
    }
}

/// One League round on `blob` with `seed`; slots 0..2 play `(code, arg)`.
pub fn run_one(blob: &[u8], seed: u64, code: u8, arg: i8) -> Run {
    let m = MapView::new(blob).expect("blob");
    let md = m.mode() as u8;
    let rate = 30u32;
    let mut w = World::new(&m, rate);
    w.hazard_seed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA9E7;
    w.variant = (seed % m.variants().max(1) as u64) as u8;
    for s in 0..MAX_PLAYERS {
        if s < AGENTS {
            rush_core::bots::intent::make_agent_seat(&mut w, &m, s);
        } else {
            w.add_player(&m, s, true);
        }
    }
    let mut ev = StepEvents::default();
    rules::begin_round(&mut w, &m, 0, target_for(md), (1u16 << MAX_PLAYERS) - 1, rules::ROUND_INTRO_30, rules::ROUND_COUNTDOWN_30, &mut ev);
    for s in 0..ARM_SLOTS {
        let a = if arg == -2 { (s + ARM_SLOTS) as i8 } else { arg };
        let it = Intent::new(code, a);
        assert!(set_intent(&mut w, s, it), "intent {code}:{a} rejected on mode {md}");
    }
    let params = MovementParams::default();
    let cap = rate as u64 * 400;
    let mut anchor = [w.players[0].m.pos; MAX_PLAYERS];
    let mut since = [0u32; MAX_PLAYERS];
    let mut stalled = [false; MAX_PLAYERS];
    let mut in_play_ticks = [0u32; MAX_PLAYERS];
    let (mut dsum, mut dn) = (0f64, 0f64);
    let mut t = 0u64;
    while !rules::is_over(&w) && t < cap {
        ev.n = 0;
        crate::qa::qa_step(&mut w, &m, &params, &mut world::NoHasher, &mut ev);
        t += 1;
        if w.round.phase != rules::phase::RUSH {
            for i in 0..MAX_PLAYERS {
                anchor[i] = w.players[i].m.pos;
            }
            continue;
        }
        for i in 0..ARM_SLOTS {
            if rules::simulates(&w, i) && rules::simulates(&w, i + ARM_SLOTS) {
                let (a, b) = (w.players[i].m.pos, w.players[i + ARM_SLOTS].m.pos);
                let (dx, dy, dz) = ((a.x - b.x) as f64, (a.y - b.y) as f64, (a.z - b.z) as f64);
                dsum += (dx * dx + dy * dy + dz * dz).sqrt() / 1000.0;
                dn += 1.0;
            }
        }
        for i in 0..AGENTS {
            if !rules::simulates(&w, i) {
                continue;
            }
            in_play_ticks[i] += 1;
            let p = w.players[i].m.pos;
            let (dx, dy, dz) = ((p.x - anchor[i].x) as i64, (p.y - anchor[i].y) as i64, (p.z - anchor[i].z) as i64);
            if dx * dx + dy * dy + dz * dz > 500 * 500 {
                anchor[i] = p;
                since[i] = 0;
            } else {
                since[i] += 1;
                if since[i] > rate * 10 {
                    stalled[i] = true;
                }
            }
        }
    }
    let rush_len = (w.round.result.end_tick.max(w.round.rush_tick) - w.round.rush_tick) as f64 / rate as f64;
    let mut r = Run { timeout: t >= cap, ..Default::default() };
    let q_of = |s: usize| (0..w.round.result.n as usize).any(|k| w.round.result.order[k] as usize == s && w.round.result.qualified_at(k));
    for s in 0..ARM_SLOTS {
        let p = &w.players[s];
        r.time_s += match md {
            mode::RACE | mode::SURVIVAL if p.r.has(sf::DONE) => (p.r.done_tick - w.round.rush_tick) as f64 / rate as f64,
            mode::RACE | mode::SURVIVAL => rush_len,
            _ => in_play_ticks[s] as f64 / rate as f64,
        };
        r.hits += p.hits as f64;
        r.falls += p.falls as f64;
        r.qual += q_of(s) as u8 as f64;
        r.score += p.r.score as f64;
        r.height_m += p.r.height as f64 / 1000.0;
        let q = &w.players[s + ARM_SLOTS];
        r.r_hits += q.hits as f64;
        r.r_falls += q.falls as f64;
        r.r_score += q.r.score as f64;
        r.r_qual += q_of(s + ARM_SLOTS) as u8 as f64;
    }
    let k = ARM_SLOTS as f64;
    for v in [&mut r.time_s, &mut r.hits, &mut r.falls, &mut r.qual, &mut r.score, &mut r.height_m, &mut r.r_hits, &mut r.r_falls, &mut r.r_score, &mut r.r_qual] {
        *v /= k;
    }
    r.r_dist = if dn > 0.0 { dsum / dn } else { 0.0 };
    r.stall = stalled.iter().filter(|&&x| x).count() as u32;
    r.bots_qualified = (AGENTS..MAX_PLAYERS).filter(|&s| q_of(s)).count() as u32;
    r
}

fn mean(rs: &[Run]) -> Run {
    let n = rs.len().max(1) as f64;
    let mut a = Run::default();
    for r in rs {
        a.time_s += r.time_s / n;
        a.hits += r.hits / n;
        a.falls += r.falls / n;
        a.qual += r.qual / n;
        a.score += r.score / n;
        a.height_m += r.height_m / n;
        a.r_hits += r.r_hits / n;
        a.r_falls += r.r_falls / n;
        a.r_score += r.r_score / n;
        a.r_qual += r.r_qual / n;
        a.r_dist += r.r_dist / n;
        a.stall += r.stall;
        a.bots_qualified += r.bots_qualified;
        a.timeout |= r.timeout;
    }
    a.timeout = rs.iter().any(|r| r.timeout);
    a
}

pub fn qa_intents(args: &[String]) -> i32 {
    let dir = crate::arg(args, "--maps").map(std::path::PathBuf::from).unwrap_or_else(|| crate::repo_root().join("maps"));
    let runs: u64 = crate::arg(args, "--runs").and_then(|v| v.parse().ok()).unwrap_or(50);
    let only = crate::arg(args, "--map");
    let files = ["BlockPartyDash", "GooTower", "StarScramble", "CrumbleShelf"];
    let mut rows = Vec::new();
    let mut bad = 0;
    for f in files {
        if only.as_deref().is_some_and(|o| o != f) {
            continue;
        }
        let blob = std::fs::read(dir.join(format!("{f}.mapblob"))).unwrap_or_else(|e| panic!("{f}: {e}"));
        let md = MapView::new(&blob).unwrap().mode() as u8;
        for (label, code, arg) in arms(md) {
            let t0 = std::time::Instant::now();
            let seeds: Vec<u64> = (1..=runs).collect();
            let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
            let chunks: Vec<Vec<u64>> = seeds.chunks(seeds.len().div_ceil(threads)).map(|c| c.to_vec()).collect();
            let rs: Vec<Run> = std::thread::scope(|sc| {
                let hs: Vec<_> = chunks.iter().map(|c| sc.spawn(|| c.iter().map(|&s| run_one(&blob, s, code, arg)).collect::<Vec<_>>())).collect();
                hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
            });
            let a = mean(&rs);
            if a.bots_qualified > 0 || a.timeout {
                bad += 1;
            }
            println!(
                "{f:15} {label:18} n={runs:3} time {:6.1}s hits {:5.2} falls {:5.2} qual {:4.2} score {:5.2} height {:5.1}m | rival hits {:5.2} falls {:5.2} score {:5.2} qual {:4.2} dist {:5.1}m | stall {:3} botsQ {} timeout {} ({:.0}s)",
                a.time_s, a.hits, a.falls, a.qual, a.score, a.height_m, a.r_hits, a.r_falls, a.r_score, a.r_qual, a.r_dist, a.stall, a.bots_qualified, a.timeout, t0.elapsed().as_secs_f64()
            );
            rows.push(json!({
                "map": f, "mode": md, "arm": label, "runs": runs,
                "time_s": a.time_s, "hits": a.hits, "falls": a.falls, "qual": a.qual, "score": a.score, "height_m": a.height_m,
                "rival_hits": a.r_hits, "rival_falls": a.r_falls, "rival_score": a.r_score, "rival_qual": a.r_qual, "rival_dist_m": a.r_dist,
                "stall": a.stall, "bots_qualified": a.bots_qualified, "timeout": a.timeout,
            }));
        }
    }
    if let Some(p) = crate::arg(args, "--json") {
        std::fs::write(&p, serde_json::to_string_pretty(&rows).unwrap()).unwrap();
    }
    if bad == 0 {
        0
    } else {
        1
    }
}
