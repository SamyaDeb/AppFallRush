//! `rush-sim c1 …`: C1 (bounded CU per `step_slice`) native tools.
//!
//! ```text
//! rush-sim c1 stall [--reps N] [files…]   native µs per bot brain / per step_slice call on the saved stall Worlds
//!                                         (default: docs/proof/a3/stall/*.bin; min of N repeats, default 50)
//! ```
//! A stall file is `World::to_bytes` at the start of the stalled tick followed by the 12 intents (2 bytes each) that
//! `advance_beat` applied for that beat (`docs/proof/a3/stall-core-request.md`).

use crate::qa::Sha;
use rush_core::bots::intent::Intent;
use rush_core::collide::Scene;
use rush_core::config::MovementParams;
use rush_core::mapblob::MapView;
use rush_core::world::{self, StepEvents, World, BOT_WORK, MAX_PLAYERS, SLICE_WORK};
use std::time::{Duration, Instant};

pub fn cmd(args: &[String]) -> i32 {
    match args.get(1).map(|s| s.as_str()) {
        Some("stall") => stall(args),
        _ => {
            eprintln!("usage: rush-sim c1 stall [--reps N] [files…]");
            2
        }
    }
}

/// The map blobs by World `map_key` (0..3 = deal maps, else the lobby), as the program indexes them.
pub fn blobs() -> Vec<Vec<u8>> {
    let root = crate::repo_root();
    ["BlockPartyDash", "GooTower", "StarScramble", "CrumbleShelf", "Lobby"].iter().map(|f| std::fs::read(root.join(format!("maps/{f}.mapblob"))).unwrap()).collect()
}

pub fn blob_of(w: &World) -> usize {
    let id = if w.round_index >= 1 { w.map_key } else { rush_core::deal::LOBBY };
    if (id as usize) < 4 {
        id as usize
    } else {
        4
    }
}

/// The stall World with its beat's intents.
pub fn load_stall(f: &[u8]) -> Box<World> {
    let (bytes, intents) = f.split_at(f.len() - 24);
    let mut w = Box::new(World::from_bytes(bytes).expect("stall world"));
    for s in 0..MAX_PLAYERS {
        w.intents[s] = Intent::from_bytes([intents[2 * s], intents[2 * s + 1]]);
    }
    w
}

pub fn stall_files(args: &[String]) -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = args.iter().skip(2).filter(|a| a.ends_with(".bin")).map(std::path::PathBuf::from).collect();
    if v.is_empty() {
        let d = crate::repo_root().join("docs/proof/a3/stall");
        v = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "bin")).collect();
        v.sort();
    }
    v
}

fn stall(args: &[String]) -> i32 {
    let reps: u32 = crate::arg(args, "--reps").and_then(|v| v.parse().ok()).unwrap_or(50);
    let blobs = blobs();
    let params = MovementParams::default();
    for p in stall_files(args) {
        let f = std::fs::read(&p).unwrap();
        let w0 = load_stall(&f);
        let v = MapView::new(&blobs[blob_of(&w0)]).unwrap();
        println!("{} tick {} map {} intents {:?}", p.file_name().unwrap().to_string_lossy(), w0.tick + 1, w0.map_key, (0..12).map(|s| w0.intents[s].to_bytes()).collect::<Vec<_>>());
        // per-slot bot brain (as stall_probe: BOT_WORK cap from 0, the scene of the stalled tick)
        let only: Option<usize> = crate::arg(args, "--slot").and_then(|v| v.parse().ok());
        let mut line = String::new();
        let mut total = Duration::ZERO;
        for slot in 0..MAX_PLAYERS {
            if only.is_some_and(|o| o != slot) {
                continue;
            }
            let mut best = Duration::MAX;
            let mut work = 0;
            for _ in 0..reps {
                let mut w = w0.clone();
                let mut h = Sha;
                let mut ev = StepEvents::default();
                w.tick += 1;
                let tick = w.tick;
                rush_core::rules::director::before_tick(&mut w, &v, tick, &mut h, &mut ev);
                let cfg = w.motor_config(&params);
                let mut sc = Scene::new(v);
                world::pose_scene_into(&mut sc, &w, &v, &cfg, tick);
                rush_core::rules::begin_tick(&mut w, &v, tick, &mut ev);
                if !w.players[slot].active() || !rush_core::rules::simulates(&w, slot) || !w.players[slot].is_bot() {
                    best = Duration::ZERO;
                    break;
                }
                sc.work_cap.set(BOT_WORK);
                let c = Instant::now();
                let _ = rush_core::bots::bot_input(slot, &mut w, &v, &sc);
                best = best.min(c.elapsed());
                work = sc.work.get();
            }
            total += best;
            line += &format!(" {slot}:{:.1}us/{work}w", best.as_secs_f64() * 1e6);
        }
        println!("  bot_input per slot (min of {reps}):{line}  sum {:.1} us", total.as_secs_f64() * 1e6);
        // the tick's slices at SLICE_WORK as the chain runs them
        let mut w = w0.clone();
        let mut from = 0u8;
        let mut k = 0;
        loop {
            let mut best = Duration::MAX;
            let mut next = 0;
            let mut work = 0;
            for _ in 0..reps {
                let mut w2 = w.clone();
                let mut h = Sha;
                let mut ev = StepEvents::default();
                let mut sc = Scene::new(v);
                let c = Instant::now();
                next = world::step_slice(&mut w2, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ev, &mut sc, from, SLICE_WORK);
                best = best.min(c.elapsed());
                work = sc.work.get();
            }
            let mut h = Sha;
            let mut ev = StepEvents::default();
            let mut sc = Scene::new(v);
            let n2 = world::step_slice(&mut w, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ev, &mut sc, from, SLICE_WORK);
            assert_eq!(n2, next);
            println!("  slice {k}: from {from:2} -> {next:2}  {:.1} us  work {work}", best.as_secs_f64() * 1e6);
            from = next;
            k += 1;
            if from == 0 {
                break;
            }
        }
        println!("  end hash {:016x}", w.hash());
    }
    0
}

/// C1 added 8 bytes to `Scene` (3,912 → 3,920) (the route table's usable memo); the program builds a `Scene` inside one 4 KB sBPF
/// frame (`heap_scene`), so it must stay well under 4,096 bytes.
#[test]
fn scene_fits_one_sbf_frame() {
    let n = core::mem::size_of::<Scene>();
    eprintln!("Scene {n} B, World {} B", core::mem::size_of::<World>());
    assert!(n <= 3936, "Scene {n} B");
}
