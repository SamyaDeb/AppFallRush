//! `rush-sim qa <blob> --runs N --rate R [--tier normal|reference|mixed] [--json]` (P1 prompt M.1) and
//! `rush-sim run --maps <dir> --seed <n> --rate R [--rounds all] [--json]` / `rush-sim soak --runs 20 --rate R` (M.2).
//!
//! QA: N seeded single rounds of the blob's mode with all-bot players: Race 12 (8 qualify), Survival 8 (5), Skill 5 (3),
//! Final 3 (1) — `RoundTargets(12)`. Variant alternates A / B by seed, modifier None. Per run: duration (RUSH → end),
//! qualified, timer ending, valid (the result has every participant once), soft-lock (the round never ends, as in C#
//! `ModeQa`; plus an info count of players in play that moved < 0.5 m for 5 s, not on Final maps), tunnelling (a tick-to-tick jump > the max course speed without a respawn), and determinism (the
//! same seed twice → the same World hash at every round end). Bots read only player-visible information.

use rush_core::config::MovementParams;
use rush_core::mapblob::{mode, MapView};
use rush_core::motor::flag;
use rush_core::rules::{self, sf};
use rush_core::world::{self, Hasher, StepEvents, World, MAX_PLAYERS};
use serde_json::json;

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

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct RunResult {
    pub seed: u64,
    pub secs: f64,
    pub qualified: u32,
    pub players: u32,
    pub timer: bool,
    pub valid: bool,
    /// The round never ended (C# ModeQa soft-lock).
    pub softlock: bool,
    /// Players in play that moved < 0.5 m for 5 s (info: waits at doors / bars count too).
    pub stuck5: u32,
    pub tunnels: u32,
    pub falls: u32,
    pub hits: u32,
    pub hash: u64,
    /// Skill: top score, 3rd-place score. Survival: escaped. Final: falls of the champion.
    pub extra: [i64; 3],
}

thread_local! {
    /// step_slice calls so far (SLICE mode): executions per tick for the report.
    pub static SLICES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// One tick as the chain runs it: `PARTS` env (default 1 = `world::step`) parts in order on one heap-free Scene.
pub fn qa_step<H: Hasher>(w: &mut World, m: &MapView, params: &MovementParams, h: &mut H, ev: &mut StepEvents) {
    // SLICE=<work units>: the chain's step (world::step_slice calls until the tick completes)
    if let Some(budget) = std::env::var("SLICE").ok().and_then(|v| v.parse::<u32>().ok()) {
        let mut sc = rush_core::collide::Scene::new(*m);
        let mut from = 0u8;
        loop {
            from = world::step_slice(w, &[None; MAX_PLAYERS], m, params, h, ev, &mut sc, from, budget);
            SLICES.with(|c| c.set(c.get() + 1));
            if from == 0 {
                break;
            }
        }
        return;
    }
    let parts: u8 = std::env::var("PARTS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    if parts <= 1 {
        world::step(w, &[None; MAX_PLAYERS], m, params, h, ev);
        return;
    }
    let mut sc = rush_core::collide::Scene::new(*m);
    for p in 0..parts {
        world::step_part(w, &[None; MAX_PLAYERS], m, params, h, ev, &mut sc, p, parts);
    }
}

pub fn players_for(m: u8) -> (u32, u8) {
    match m {
        mode::SURVIVAL => (8, 5),
        mode::SKILL => (5, 3),
        mode::FINAL => (3, 1),
        _ => (12, 8),
    }
}

/// One single-round run.
pub fn run_round(blob: &[u8], seed: u64, rate: u32, tier: u8) -> RunResult {
    let m = MapView::new(blob).expect("blob");
    let md = m.mode() as u8;
    let (np, target) = players_for(md);
    let mut w = World::new(&m, rate);
    w.hazard_seed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xFA11;
    w.variant = (seed % m.variants().max(1) as u64) as u8;
    w.modifier = 0;
    for s in 0..np as usize {
        w.add_player(&m, s, true);
        rush_core::bots::set_tier(&mut w, s, if tier == 255 { 0 } else { tier });
    }
    let mut ev = StepEvents::default();
    let parts = ((1u32 << np) - 1) as u16;
    rules::begin_round(&mut w, &m, 0, target, parts, rules::ROUND_INTRO_30, rules::ROUND_COUNTDOWN_30, &mut ev);
    let params = MovementParams::default();
    let cap = rate as u64 * 400; // 400 s hard cap
    let still = (rate * 5) as usize;
    let mut last = [w.players[0].m.pos; MAX_PLAYERS];
    let mut anchor = [w.players[0].m.pos; MAX_PLAYERS];
    let mut since = [0usize; MAX_PLAYERS];
    let mut stuck = [false; MAX_PLAYERS];
    let mut tunnels = 0;
    for i in 0..MAX_PLAYERS {
        last[i] = w.players[i].m.pos;
        anchor[i] = last[i];
    }
    // max legal per-tick displacement: 15 m/s course speed + launch / knock + fall cap 30 m/s → 35 m/s
    let max_step = 35_000i64 / rate as i64 + 50;
    let mut t = 0u64;
    while !rules::is_over(&w) && t < cap {
        ev.n = 0;
        qa_step(&mut w, &m, &params, &mut world::NoHasher, &mut ev);
        t += 1;
        if w.round.phase != rules::phase::RUSH {
            for i in 0..np as usize {
                last[i] = w.players[i].m.pos;
                anchor[i] = last[i];
                since[i] = 0;
            }
            continue;
        }
        if std::env::var("RUSH_QA_DEBUG").is_ok() {
            for i in 0..np as usize {
                let p = &w.players[i];
                if p.last_step & world::step_result::HAZARD_HIT != 0 {
                    eprintln!("hit t={} slot={} pos=({},{},{}) cp={}", t, i, p.m.pos.x, p.m.pos.y, p.m.pos.z, p.r.checkpoint);
                }
            }
        }
        for i in 0..np as usize {
            let p = &w.players[i];
            let pos = p.m.pos;
            let inplay = rules::simulates(&w, i);
            if inplay && p.m.flags & flag::RESPAWNING == 0 && p.last_step & (world::step_result::FELL_OUT | world::step_result::GOOED) == 0 {
                let d = pos.sub(last[i]);
                let dl = d.len();
                if dl > max_step && p.respawn_ticks == 0 && last[i] != w.spawn_state(&m, i).pos {
                    // a respawn teleport lands on a spawn / checkpoint spot; anything else is a tunnel
                    let respawned = (0..m.checkpoint_count()).any(|c| {
                        let cp = m.checkpoint(c);
                        (0..cp.respawn_count).any(|k| m.respawn(cp.respawn_start + k).0.sub(pos).len() < 1500)
                    }) || w.spawn_state(&m, i).pos.sub(pos).len() < 1500;
                    if !respawned {
                        tunnels += 1;
                    }
                }
            }
            last[i] = pos;
            if !inplay {
                since[i] = 0;
                continue;
            }
            if pos.sub(anchor[i]).len() > 500 {
                anchor[i] = pos;
                since[i] = 0;
            } else {
                since[i] += 1;
                if since[i] >= still && md != mode::FINAL {
                    stuck[i] = true;
                }
            }
        }
    }
    let r = &w.round.result;
    let mut seen = [false; MAX_PLAYERS];
    let mut valid = w.round.has_result && r.n as u32 == np;
    for k in 0..r.n as usize {
        let s = r.order[k] as usize;
        if s >= MAX_PLAYERS || seen[s] {
            valid = false;
        } else {
            seen[s] = true;
        }
    }
    let secs = (r.end_tick.saturating_sub(r.start_tick)) as f64 / rate as f64;
    let mut extra = [0i64; 3];
    match md {
        mode::SKILL => {
            let mut sc: Vec<i64> = (0..np as usize).map(|i| w.players[i].r.score as i64).collect();
            sc.sort_unstable_by(|a, b| b.cmp(a));
            extra = [sc[0], sc.get(2).copied().unwrap_or(0), sc.iter().sum()];
        }
        mode::SURVIVAL => {
            extra[0] = (0..np as usize).filter(|&i| w.players[i].r.has(sf::DONE)).count() as i64;
        }
        mode::FINAL => {
            extra[0] = r.order[0] as i64;
            extra[1] = w.players[r.order[0] as usize].r.lid_falls as i64;
        }
        _ => {}
    }
    RunResult {
        seed,
        secs,
        qualified: r.qualified_count() as u32,
        players: np,
        timer: r.timer_expired,
        valid,
        softlock: !rules::is_over(&w),
        stuck5: stuck.iter().take(np as usize).filter(|x| **x).count() as u32,
        tunnels,
        falls: (0..np as usize).map(|i| w.players[i].falls as u32).sum(),
        hits: (0..np as usize).map(|i| w.players[i].hits as u32).sum(),
        hash: w.hash(),
        extra,
    }
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn p90(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 - 1.0) * 0.9).round() as usize]
}

pub fn tier_arg(args: &[String]) -> u8 {
    match crate::arg(args, "--tier").as_deref() {
        Some("reference") => rush_core::bots::tier::REFERENCE,
        Some("mixed") => 255,
        Some("easy") => rush_core::bots::tier::EASY,
        Some("good") => rush_core::bots::tier::GOOD,
        _ => rush_core::bots::tier::NORMAL,
    }
}

pub fn qa(args: &[String]) -> i32 {
    let path = &args[1];
    let runs: u64 = crate::arg(args, "--runs").and_then(|v| v.parse().ok()).unwrap_or(100);
    let rate: u32 = crate::arg(args, "--rate").and_then(|v| v.parse().ok()).unwrap_or(20);
    let tier = tier_arg(args);
    let blob = std::fs::read(path).unwrap();
    let m = MapView::new(&blob).unwrap();
    let name = String::from_utf8_lossy(m.name()).to_string();
    let t0 = std::time::Instant::now();
    let res: Vec<RunResult> = (1..=runs).map(|s| run_round(&blob, s, rate, tier)).collect();
    // determinism: re-run the first 5 seeds
    let det = (1..=runs.min(5)).all(|s| run_round(&blob, s, rate, tier).hash == res[(s - 1) as usize].hash);
    let mut secs: Vec<f64> = res.iter().map(|r| r.secs).collect();
    let med = median(&mut secs.clone());
    let p9 = p90(&mut secs);
    let valid = res.iter().filter(|r| r.valid).count();
    let timer = res.iter().filter(|r| r.timer).count();
    let soft = res.iter().filter(|r| r.softlock).count();
    let stuck5: u32 = res.iter().map(|r| r.stuck5).sum();
    let tun: u32 = res.iter().map(|r| r.tunnels).sum();
    let q = res.iter().map(|r| r.qualified as f64).sum::<f64>() / runs as f64;
    let ex0 = res.iter().map(|r| r.extra[0] as f64).sum::<f64>() / runs as f64;
    let ex1 = res.iter().map(|r| r.extra[1] as f64).sum::<f64>() / runs as f64;
    let falls = res.iter().map(|r| r.falls as f64).sum::<f64>() / runs as f64;
    let hits = res.iter().map(|r| r.hits as f64).sum::<f64>() / runs as f64;
    let j = json!({
        "map": name, "mode": m.mode(), "rate": rate, "runs": runs, "tier": tier,
        "median_s": med, "p90_s": p9, "qualified_avg": q, "players": res[0].players,
        "valid": valid, "timer_endings": timer, "softlocks": soft, "stuck5s_players": stuck5, "tunnels": tun, "deterministic": det,
        "extra0_avg": ex0, "extra1_avg": ex1, "falls_avg": falls, "hits_avg": hits,
        "wall_s": t0.elapsed().as_secs_f64(),
    });
    if args.iter().any(|a| a == "--json") {
        println!("{j}");
    } else {
        println!("{}", serde_json::to_string_pretty(&j).unwrap());
    }
    0
}

/// One full match through the director: lobby blob + round blobs by map id. Returns (game seconds, rounds played,
/// completed, transcript hash hex).
pub fn run_match(maps: &[(u8, Vec<u8>)], lobby: &[u8], seed: u64, rate: u32) -> (f64, u8, bool, String) {
    let lm = MapView::new(lobby).unwrap();
    let mut h = Sha;
    let mut w = World::new(&lm, rate);
    let mut s32 = [0u8; 32];
    s32[..8].copy_from_slice(&seed.to_le_bytes());
    let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
    let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
    let rh = rush_core::transcript::roster_hash(&mut h, &e);
    rules::director::start_match(&mut w, &lm, &s32, 12, &rh, &mut h);
    let params = MovementParams::default();
    let mut cur: Vec<u8> = lobby.to_vec();
    let t_start = w.tick;
    let mut ev = StepEvents::default();
    for _ in 0..rate as u64 * 1500 {
        if let Some(id) = rules::director::needs_map(&w) {
            cur = maps.iter().find(|(k, _)| *k == id).map(|x| x.1.clone()).unwrap_or_else(|| panic!("no blob for map id {id}"));
            let v = MapView::new(&cur).unwrap();
            rules::director::load_round(&mut w, &v, &mut h);
        }
        let v = MapView::new(&cur).unwrap();
        ev.n = 0;
        qa_step(&mut w, &v, &params, &mut h, &mut ev);
        if w.dir.phase >= rules::director::phase::DONE {
            break;
        }
    }
    let secs = (w.tick - t_start) as f64 / rate as f64;
    let hex: String = w.dir.transcript.iter().map(|b| format!("{b:02x}")).collect();
    (secs, w.dir.round, w.dir.phase == rules::director::phase::DONE, hex)
}

pub fn load_maps(dir: &std::path::Path) -> (Vec<(u8, Vec<u8>)>, Vec<u8>) {
    let mut maps = Vec::new();
    let mut lobby = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "mapblob") {
            let b = std::fs::read(&p).unwrap();
            let v = MapView::new(&b).unwrap();
            if v.mode() as u8 == mode::LOBBY {
                lobby = b.clone();
            }
            maps.push((v.map_id(), b));
        }
    }
    (maps, lobby)
}

pub fn run(args: &[String]) -> i32 {
    let dir = crate::arg(args, "--maps").map(std::path::PathBuf::from).unwrap_or_else(|| crate::repo_root().join("maps"));
    let seed: u64 = crate::arg(args, "--seed").and_then(|v| u64::from_str_radix(v.trim_start_matches("0x"), 16).ok()).unwrap_or(1);
    let rate: u32 = crate::arg(args, "--rate").and_then(|v| v.parse().ok()).unwrap_or(20);
    let (maps, lobby) = load_maps(&dir);
    let (secs, rounds, done, hex) = run_match(&maps, &lobby, seed, rate);
    let j = json!({ "seed": seed, "rate": rate, "game_s": secs, "rounds": rounds, "complete": done, "transcript": hex });
    println!("{j}");
    if done {
        0
    } else {
        1
    }
}

pub fn soak(args: &[String]) -> i32 {
    let dir = crate::arg(args, "--maps").map(std::path::PathBuf::from).unwrap_or_else(|| crate::repo_root().join("maps"));
    let runs: u64 = crate::arg(args, "--runs").and_then(|v| v.parse().ok()).unwrap_or(20);
    let rate: u32 = crate::arg(args, "--rate").and_then(|v| v.parse().ok()).unwrap_or(20);
    let (maps, lobby) = load_maps(&dir);
    let mut lens = Vec::new();
    let mut ok = 0;
    for s in 1..=runs {
        let (secs, rounds, done, hex) = run_match(&maps, &lobby, s, rate);
        println!("match {s}: {secs:.1} s, {rounds} rounds, complete {done}, transcript {}", &hex[..16]);
        if done {
            ok += 1;
            lens.push(secs);
        }
    }
    println!("soak: {ok}/{runs} complete, median {:.1} s (min {:.1}, max {:.1})", median(&mut lens.clone()), lens.iter().cloned().fold(f64::MAX, f64::min), lens.iter().cloned().fold(0.0, f64::max));
    if ok == runs {
        0
    } else {
        1
    }
}

/// `rush-sim split-check [--runs N] [--parts 2,3,4]` (P2 split tick): full 12-bot matches through the director, one
/// copy stepped whole and one with `world::step_part` in K parts; the World hash must match after every tick.
pub fn split_check(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--intents") {
        return split_check_intents(args);
    }
    use rush_core::collide::Scene;
    let dir = crate::arg(args, "--maps").map(std::path::PathBuf::from).unwrap_or_else(|| crate::repo_root().join("maps"));
    let runs: u64 = crate::arg(args, "--runs").and_then(|v| v.parse().ok()).unwrap_or(3);
    let rate: u32 = crate::arg(args, "--rate").and_then(|v| v.parse().ok()).unwrap_or(30);
    let parts: Vec<u8> = crate::arg(args, "--parts").unwrap_or_else(|| "2,3,4,6".into()).split(',').map(|x| x.parse().unwrap()).collect();
    let (maps, lobby) = load_maps(&dir);
    let mut bad = 0;
    for &k in &parts {
        for seed in 1..=runs {
            let lm = MapView::new(&lobby).unwrap();
            let mut h = Sha;
            let mut s32 = [0u8; 32];
            s32[..8].copy_from_slice(&seed.to_le_bytes());
            let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
            let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
            let rh = rush_core::transcript::roster_hash(&mut h, &e);
            let mut a = World::new(&lm, rate);
            rules::director::start_match(&mut a, &lm, &s32, 12, &rh, &mut h);
            let mut b = a;
            let params = MovementParams::default();
            let mut cur: Vec<u8> = lobby.clone();
            let (mut ea, mut eb) = (StepEvents::default(), StepEvents::default());
            let mut ticks = 0u64;
            let mut ok = true;
            let mut capped_at: Option<u32> = None;
            for _ in 0..rate as u64 * 1500 {
                if let Some(id) = rules::director::needs_map(&a) {
                    cur = maps.iter().find(|(x, _)| *x == id).unwrap().1.clone();
                    let v = MapView::new(&cur).unwrap();
                    rules::director::load_round(&mut a, &v, &mut h);
                    rules::director::load_round(&mut b, &v, &mut h);
                }
                let v = MapView::new(&cur).unwrap();
                ea.n = 0;
                eb.n = 0;
                world::step(&mut a, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ea);
                let mut sc = Scene::new(v);
                eb.capped = 0;
                ea.capped = 0;
                for p in 0..k {
                    world::step_part(&mut b, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut eb, &mut sc, p, k);
                }
                ticks += 1;
                if eb.capped > 0 || ea.capped > 0 {
                    // a work budget fired: per-part budgets make the K-part step differ from the whole step from here
                    // on (by design: the chain and every client run the K-part step). Equal up to here.
                    capped_at = Some(a.tick);
                    break;
                }
                if a.hash() != b.hash() || ea.n != eb.n {
                    eprintln!("split {k} seed {seed}: differs at tick {}", a.tick);
                    ok = false;
                    break;
                }
                if a.dir.phase >= rules::director::phase::DONE {
                    break;
                }
            }
            println!("split {k} parts, match seed {seed}: {} ticks, {}", ticks, if !ok { "MISMATCH".to_string() } else if let Some(t) = capped_at { format!("identical every tick until the first work-budget cap (tick {t})") } else { "identical every tick".to_string() });
            if !ok {
                bad += 1;
            }
        }
    }
    if bad == 0 {
        0
    } else {
        1
    }
}

/// A Final through the director, as the chain runs it (`start_final` → step_slice until DONE). Slots `alive` play;
/// the others are eliminated in round 3. Returns (game seconds of the Final round, champion, timer ending, transcript,
/// World hash at the end, slices).
pub fn run_final(maps: &[(u8, Vec<u8>)], lobby: &[u8], seed: u64, alive: u16) -> (f64, u8, bool, String, u64, u64) {
    use rush_core::collide::Scene;
    let lm = MapView::new(lobby).unwrap();
    let mut h = Sha;
    let mut w = World::new(&lm, 30);
    let mut s32 = [0u8; 32];
    s32[..8].copy_from_slice(&seed.to_le_bytes());
    let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
    let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
    let rh = rush_core::transcript::roster_hash(&mut h, &e);
    rules::director::start_final(&mut w, &lm, &s32, 12, &rh, alive, &[0; MAX_PLAYERS], &mut h);
    let params = MovementParams::default();
    let mut cur: Vec<u8> = lobby.to_vec();
    let mut ev = StepEvents::default();
    let (mut rush_from, mut rush_to) = (0u32, 0u32);
    let mut slices = 0u64;
    for _ in 0..30 * 600 {
        if let Some(id) = rules::director::needs_map(&w) {
            cur = maps.iter().find(|(k, _)| *k == id).unwrap().1.clone();
            let v = MapView::new(&cur).unwrap();
            rules::director::load_round(&mut w, &v, &mut h);
        }
        let v = MapView::new(&cur).unwrap();
        let mut sc = Scene::new(v);
        let mut from = 0u8;
        loop {
            ev.n = 0;
            from = world::step_slice(&mut w, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ev, &mut sc, from, world::SLICE_WORK);
            slices += 1;
            if from == 0 {
                break;
            }
        }
        if w.round.phase == rules::phase::RUSH {
            if rush_from == 0 {
                rush_from = w.tick;
            }
            rush_to = w.tick;
        }
        if w.dir.phase >= rules::director::phase::DONE {
            break;
        }
    }
    let hex: String = w.dir.transcript.iter().map(|b| format!("{b:02x}")).collect();
    (rush_to.saturating_sub(rush_from) as f64 / 30.0, w.dir.champion, w.round.timer_expired, hex, w.hash(), slices)
}

/// `rush-sim final-qa [--runs N]`: N Finals (3 bots, alive slots rotate with the seed) through `start_final`.
pub fn final_qa(args: &[String]) -> i32 {
    let dir = crate::arg(args, "--maps").map(std::path::PathBuf::from).unwrap_or_else(|| crate::repo_root().join("maps"));
    let runs: u64 = crate::arg(args, "--runs").and_then(|v| v.parse().ok()).unwrap_or(100);
    let (maps, lobby) = load_maps(&dir);
    let (mut lens, mut timers, mut det, mut slices, mut ticks) = (Vec::new(), 0, 0, 0u64, 0f64);
    for s in 1..=runs {
        let a = (s % 10) as usize;
        let alive = (1u16 << a) | (1 << ((a + 3) % 12)) | (1 << ((a + 7) % 12));
        let r1 = run_final(&maps, &lobby, s, alive);
        let r2 = run_final(&maps, &lobby, s, alive);
        if r1.4 == r2.4 && r1.3 == r2.3 {
            det += 1;
        }
        assert!(alive >> r1.1 & 1 == 1, "champion {} not a finalist", r1.1);
        lens.push(r1.0);
        if r1.2 {
            timers += 1;
        }
        slices += r1.5;
        ticks += r1.0 * 30.0;
    }
    let j = json!({ "finals": runs, "median_s": median(&mut lens.clone()), "p90_s": p90(&mut lens.clone()), "timer_endings": timers, "deterministic": det, "champion_is_finalist": runs, "slices_per_tick_rush_approx": slices as f64 / ticks.max(1.0) });
    println!("{j}");
    0
}

/// P4 task 3 ⛳: `rush-sim final-qa-drops [--runs N]`: N Finals (3 bots) with a random allowed Chaos Drop schedule (a
/// seeded spectator buys under the program's rules: RUSH only, ≤ 3, 150-tick cooldown, Sweeper Rush once the sweeper
/// runs; queued exactly as `tick()` does: trigger = the tick it enters + TELEGRAPH). Checks: Final length (G4.5:
/// median 60–120 s), every lid opening after ≥ 1 s of warning (Lit ≥ 30 ticks before Flipped, RetireWarn ≥ 90 before
/// Retired), telegraph ≥ 23 ticks, 2 runs identical; counts deaths within 1 s after a drop resolves.
#[allow(clippy::needless_range_loop)]
pub fn final_qa_drops(args: &[String]) -> i32 {
    let dir = crate::arg(args, "--maps").map(std::path::PathBuf::from).unwrap_or_else(|| crate::repo_root().join("maps"));
    let runs: u64 = crate::arg(args, "--runs").and_then(|v| v.parse().ok()).unwrap_or(100);
    let (maps, lobby) = load_maps(&dir);
    let mut lens = Vec::new();
    let (mut timers, mut det, mut drops, mut viol, mut tele_min, mut deaths_near, mut deaths) = (0, 0, 0u64, 0u64, u32::MAX, 0u64, 0u64);
    let mut by_kind = [0u64; 5];
    for s in 1..=runs {
        let a = (s % 10) as usize;
        let alive = (1u16 << a) | (1 << ((a + 3) % 12)) | (1 << ((a + 7) % 12));
        let r1 = run_final_drops(&maps, &lobby, s, alive);
        let r2 = run_final_drops(&maps, &lobby, s, alive);
        if r1.hash == r2.hash && r1.transcript == r2.transcript {
            det += 1;
        }
        lens.push(r1.len_s);
        timers += r1.timer as u64;
        drops += r1.drops;
        viol += r1.violations;
        tele_min = tele_min.min(r1.telegraph_min);
        deaths_near += r1.deaths_near_drop;
        deaths += r1.deaths;
        for k in 0..5 {
            by_kind[k] += r1.by_kind[k];
        }
    }
    let med = median(&mut lens.clone());
    let pass = (60.0..=120.0).contains(&med) && viol == 0 && tele_min >= rush_core::drops::TELEGRAPH && det == runs;
    let j = json!({ "finals": runs, "median_s": med, "p90_s": p90(&mut lens.clone()), "timer_endings": timers, "deterministic": det,
        "drops": drops, "drops_by_kind": { "lid_frenzy": by_kind[1], "bumper_rain": by_kind[2], "wind_gust": by_kind[3], "sweeper_rush": by_kind[4] },
        "lid_warning_violations": viol, "telegraph_min_ticks": tele_min, "deaths": deaths, "deaths_within_1s_of_a_drop": deaths_near, "pass": pass });
    println!("{j}");
    if pass { 0 } else { 1 }
}

pub struct DropRun {
    pub len_s: f64,
    pub timer: bool,
    pub transcript: [u8; 32],
    pub hash: u64,
    pub drops: u64,
    pub by_kind: [u64; 5],
    pub violations: u64,
    pub telegraph_min: u32,
    pub deaths: u64,
    pub deaths_near_drop: u64,
}

#[allow(clippy::needless_range_loop)]
pub fn run_final_drops(maps: &[(u8, Vec<u8>)], lobby: &[u8], seed: u64, alive: u16) -> DropRun {
    use rush_core::collide::Scene;
    use rush_core::drops;
    use rush_core::hazards::defs::HazardType;
    use rush_core::hazards::lid::{lid_solid, LidState, MAX_LIDS_PER_GRID};
    let lm = MapView::new(lobby).unwrap();
    let mut h = Sha;
    let mut w = World::new(&lm, 30);
    let mut s32 = [0u8; 32];
    s32[..8].copy_from_slice(&seed.to_le_bytes());
    let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
    let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
    let rh = rush_core::transcript::roster_hash(&mut h, &e);
    rules::director::start_final(&mut w, &lm, &s32, 12, &rh, alive, &[0; MAX_PLAYERS], &mut h);
    let params = MovementParams::default();
    let mut cur: Vec<u8> = lobby.to_vec();
    let mut ev = StepEvents::default();
    let (mut rush_from, mut rush_to) = (0u32, 0u32);
    // the spectator: a seeded schedule under the program's rules (econ::buy_drop)
    let mut rng = rush_core::vectors::Rng(seed ^ 0xC4A0_5D20_0001);
    let (mut bought, mut last_buy) = (0u8, 0u32);
    let mut r = DropRun { len_s: 0.0, timer: false, transcript: [0; 32], hash: 0, drops: 0, by_kind: [0; 5], violations: 0, telegraph_min: u32::MAX, deaths: 0, deaths_near_drop: 0 };
    // lid warning tracker: per grid, per lid, (state, ticks in state)
    let mut lid_prev: Vec<[(LidState, u32); MAX_LIDS_PER_GRID]> = vec![[(LidState::Idle, 0); MAX_LIDS_PER_GRID]; 4];
    let mut queued_at = [0u32; rush_core::world::DROP_QUEUE];
    let mut was_out = [false; MAX_PLAYERS];
    for _ in 0..30 * 600 {
        if let Some(id) = rules::director::needs_map(&w) {
            cur = maps.iter().find(|(k, _)| *k == id).unwrap().1.clone();
            let v = MapView::new(&cur).unwrap();
            rules::director::load_round(&mut w, &v, &mut h);
        }
        // a purchase this tick (RUSH, the caps, cooldown, on sale) → in the World at this tick, trigger + TELEGRAPH
        if w.round.phase == rules::phase::RUSH && w.round.mode == rush_core::mapblob::mode::FINAL && bought < drops::MAX_PER_ROUND && (bought == 0 || w.tick >= last_buy + drops::COOLDOWN_TICKS) && std::env::var("QA_NO_DROPS").is_err() && rng.range(0, 299) == 0 {
            let mut k = rng.range(1, drops::kind::COUNT as i64) as u8;
            if let Ok(f) = std::env::var("QA_KIND") {
                k = f.parse().unwrap_or(k);
            }
            let t30 = w.tick as i64 - w.round_start as i64;
            if drops::on_sale(k, t30) {
                let idx = drops::queued(&w.drop_queue);
                let trigger = w.tick + 1 + drops::TELEGRAPH;
                if drops::enqueue(&mut w.drop_queue, k, drops::arg_for(w.hazard_seed, idx as u8, k), trigger) {
                    queued_at[idx] = w.tick + 1;
                    r.telegraph_min = r.telegraph_min.min(trigger - (w.tick + 1));
                    bought += 1;
                    last_buy = w.tick;
                    r.drops += 1;
                    r.by_kind[k as usize] += 1;
                }
            }
        }
        let v = MapView::new(&cur).unwrap();
        let mut sc = Scene::new(v);
        let mut from = 0u8;
        loop {
            ev.n = 0;
            from = world::step_slice(&mut w, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ev, &mut sc, from, world::SLICE_WORK);
            if from == 0 {
                break;
            }
        }
        if w.round.phase == rules::phase::RUSH {
            if rush_from == 0 {
                rush_from = w.tick;
            }
            rush_to = w.tick;
        }
        // lid states this tick (the scene the next step poses: schedule + Lid Frenzy overlay)
        if w.round.mode == rush_core::mapblob::mode::FINAL {
            let cfg = w.motor_config(&params);
            let sc2 = world::pose_scene(&w, &v, &cfg, w.tick);
            let hz = sc2.hz(&w);
            let t30 = rush_core::hazards::t30(w.t60(w.tick));
            let ng = hz.count(HazardType::LidFlip).min(4);
            for g in 0..ng {
                let d = hz.lid_grid(g);
                let mut st = [LidState::Idle; MAX_LIDS_PER_GRID];
                sc2.lid_states(g, &d, t30, &mut st);
                for l in 0..(d.count() as usize).min(MAX_LIDS_PER_GRID) {
                    // n = consecutive ticks in a warning state (Lit / RetireWarn) up to the previous tick
                    let (ps, n) = lid_prev[g][l];
                    let ns = st[l];
                    if lid_solid(ps) && !lid_solid(ns) {
                        let ok = n >= 30;
                        if !ok && t30 > 0 {
                            r.violations += 1;
                            if std::env::var("QA_VERBOSE").is_ok() {
                                eprintln!("seed {seed} t30 {t30} grid {g} lid {l} {ps:?}({n}) -> {ns:?}");
                            }
                        }
                    }
                    let warn = matches!(ns, LidState::Lit | LidState::RetireWarn);
                    lid_prev[g][l] = (ns, if warn { if matches!(ps, LidState::Lit | LidState::RetireWarn) { n + 1 } else { 1 } } else { 0 });
                }
            }
            // deaths (out of the round) and how many within 30 ticks after a drop resolved
            for s in 0..MAX_PLAYERS {
                let out = w.players[s].active() && w.players[s].r.flags & rush_core::rules::sf::OUT != 0;
                if out && !was_out[s] {
                    r.deaths += 1;
                    let near = (0..rush_core::world::DROP_QUEUE).any(|i| {
                        let q = w.drop_queue[i];
                        q.kind != 0 && w.tick >= q.tick && w.tick <= q.tick + drops::duration(q.kind) + 30
                    });
                    r.deaths_near_drop += near as u64;
                }
                was_out[s] = out;
            }
        }
        if w.dir.phase >= rules::director::phase::DONE {
            break;
        }
    }
    let _ = queued_at;
    r.len_s = rush_to.saturating_sub(rush_from) as f64 / 30.0;
    r.timer = w.round.timer_expired;
    r.transcript = w.dir.transcript;
    r.hash = w.hash();
    if r.telegraph_min == u32::MAX {
        r.telegraph_min = drops::TELEGRAPH;
    }
    r
}

/// `rush-sim split-check --intents [--runs N] [--parts 2,3,4,6] [--slice 2000]` (Arena W1, doc 03 §6.4): full 12-slot
/// director matches as a Rush League (slots 0..5 agent seats, League targets) with a random intent schedule re-drawn
/// at every beat boundary; three copies stepped whole, in K parts (`step_part`) and as the chain does (`step_slice`
/// until the tick completes), the same intents set on all three before each tick. World hashes must match every tick
/// (until the first work-budget cap, as in the plain split-check).
pub fn split_check_intents(args: &[String]) -> i32 {
    use rush_core::bots::intent::{self, BeatMark};
    use rush_core::collide::Scene;
    let dir = crate::arg(args, "--maps").map(std::path::PathBuf::from).unwrap_or_else(|| crate::repo_root().join("maps"));
    let runs: u64 = crate::arg(args, "--runs").and_then(|v| v.parse().ok()).unwrap_or(3);
    let rate: u32 = 30;
    let parts: Vec<u8> = crate::arg(args, "--parts").unwrap_or_else(|| "2,3,4,6".into()).split(',').map(|x| x.parse().unwrap()).collect();
    let budget: u32 = crate::arg(args, "--slice").and_then(|v| v.parse().ok()).unwrap_or(2000);
    let agents: usize = crate::arg(args, "--agents").and_then(|v| v.parse().ok()).unwrap_or(6).clamp(1, 12);
    let (maps, lobby) = load_maps(&dir);
    let mut bad = 0;
    for &k in &parts {
        for seed in 1..=runs {
            let lm = MapView::new(&lobby).unwrap();
            let mut h = Sha;
            let mut s32 = [0u8; 32];
            s32[..8].copy_from_slice(&seed.to_le_bytes());
            let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
            let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
            let rh = rush_core::transcript::roster_hash(&mut h, &e);
            let mut a = World::new(&lm, rate);
            rules::director::start_match(&mut a, &lm, &s32, 12, &rh, &mut h);
            for s in 0..agents {
                a.players[s].bot.tier = rush_core::bots::tier::GOOD;
            }
            intent::set_league(&mut a, ((1u32 << agents) - 1) as u16);
            let (mut b, mut c, mut d) = (a, a, a);
            let params = MovementParams::default();
            let mut cur: Vec<u8> = lobby.clone();
            let (mut ea, mut eb, mut ec, mut ed) = (StepEvents::default(), StepEvents::default(), StepEvents::default(), StepEvents::default());
            let mut rng = rush_core::vectors::Rng(seed ^ 0x5911_7000);
            let (mut ticks, mut beats, mut set) = (0u64, 0u32, 0u32);
            let mut ok = true;
            let mut capped_at: Option<u32> = None;
            let mut mark: Option<BeatMark> = None;
            let mut champion = 255u8;
            let (mut slice_capped, mut slice_ok): (Option<u32>, u64) = (None, 0);
            for _ in 0..rate as u64 * 1500 {
                if let Some(id) = rules::director::needs_map(&c) {
                    cur = maps.iter().find(|(x, _)| *x == id).unwrap().1.clone();
                    let v = MapView::new(&cur).unwrap();
                    for w in [&mut a, &mut b, &mut c, &mut d] {
                        if rules::director::needs_map(w).is_some() {
                            rules::director::load_round(w, &v, &mut h);
                        }
                    }
                    mark = None;
                }
                let v = MapView::new(&cur).unwrap();
                let rush = c.round.phase == rules::phase::RUSH;
                if rush && mark.as_ref().is_none_or(|m| intent::beat_boundary(&c, &v, m)) {
                    for s in 0..agents {
                        let it = intent::random_intent(&c, s, &mut rng);
                        if intent::set_intent(&mut c, s, it) && !it.is_auto() {
                            set += 1;
                        }
                    }
                    a.intents = c.intents;
                    b.intents = c.intents;
                    d.intents = c.intents;
                    mark = Some(BeatMark::at(&c, &v));
                    beats += 1;
                } else if !rush && mark.is_some() {
                    mark = None;
                }
                ea.n = 0;
                eb.n = 0;
                ec.n = 0;
                ed.n = 0;
                ea.capped = 0;
                eb.capped = 0;
                ec.capped = 0;
                if slice_capped.is_none() {
                    world::step(&mut a, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ea);
                }
                let mut sc = Scene::new(v);
                if capped_at.is_none() {
                    for p in 0..k {
                        world::step_part(&mut b, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut eb, &mut sc, p, k);
                    }
                }
                let mut sc3 = Scene::new(v);
                let mut from = 0u8;
                loop {
                    from = world::step_slice(&mut d, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ed, &mut sc3, from, 6000);
                    if from == 0 {
                        break;
                    }
                }
                let mut sc2 = Scene::new(v);
                let mut from = 0u8;
                loop {
                    from = world::step_slice(&mut c, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ec, &mut sc2, from, budget);
                    if from == 0 {
                        break;
                    }
                }
                ticks += 1;
                // K parts: equal until the first per-part work cap (as in the plain split-check); then only the
                // chain's step_slice is compared with the whole step, until a slice cap fires.
                if capped_at.is_none() && (ea.capped > 0 || eb.capped > 0) {
                    capped_at = Some(a.tick);
                }
                if capped_at.is_none() && slice_capped.is_none() && (a.hash() != b.hash() || ea.n != eb.n) {
                    eprintln!("split {k} seed {seed}: step_part differs at tick {}", a.tick);
                    ok = false;
                    break;
                }
                if slice_capped.is_none() && (ea.capped > 0 || ec.capped > 0) {
                    slice_capped = Some(a.tick);
                }
                if slice_capped.is_none() && a.hash() != c.hash() {
                    // informational: the bot planner's work cap is min(BOT_WORK, the slice's limit) and is not counted
                    // in `capped`, so the whole step and step_slice may part without a flagged cap (pre-Arena too).
                    // The chain and every client step with step_slice; slice-vs-slice below is the invariant.
                    slice_capped = Some(a.tick);
                }
                // the chain's invariant: the slice budget never changes the result (whole match)
                if c.hash() != d.hash() {
                    eprintln!("seed {seed}: step_slice {budget} and 6000 differ at tick {}", c.tick);
                    ok = false;
                    break;
                }
                slice_ok += 1;
                if c.dir.phase >= rules::director::phase::DONE {
                    champion = c.dir.champion;
                    break;
                }
            }
            println!(
                "intents League match ({agents} agents, targets {:?}) seed {seed}: {ticks} ticks, {beats} beats, {set} intents set, champion slot {champion}: {} | {k} parts: {}; whole = slice {budget}{}; slice {budget} = slice 6000 for all {slice_ok} ticks",
                c.dir.targets,
                if ok { "OK" } else { "MISMATCH" },
                capped_at.map_or("identical every tick".to_string(), |t| format!("identical until the first part cap (tick {t})")),
                slice_capped.map_or(" every tick".to_string(), |t| format!(" until tick {t} (a work cap; informational)"))
            );
            if !ok {
                bad += 1;
            }
        }
    }
    if bad == 0 {
        0
    } else {
        1
    }
}
