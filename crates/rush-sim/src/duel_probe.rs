//! `rush-sim duel-probe --maps <dir> <dump.bin> …` (Phase E gate 0, FIN-03): does a Duel Final run to the human's end?
//!
//! Each dump is a chain-recorded League match (W3PV1, `crates/rush-core-sbf-check/tests/gated.rs` `play`; format in
//! `tools/arena-w3/preview-check/main.rs`). The probe takes the chain World at the first gate of the Final (director
//! round 4: the champion's pre-Final World), reads the champion (the best-placed AGENT of the recorded Final) from the
//! last gate, then re-runs the Final from the pre-Final World with:
//! - every seat non-BOT (`pf::BOT` cleared; AGENT and every other flag kept), so no bot brain runs;
//! - the "human" in the champion's slot (one of the input scripts below), every other seat no input (`None`, which
//!   repeats the last command for `REPEAT_TICKS` and then is NEUTRAL).
//!
//! Pass: the Final ends only when the human is out, or at the timer (`rush_end`). Fail: it ends while the human is
//! still in play before the timer (timed.rs `count_in_play <= 1`). rush-core is used as is; nothing in it changes.
use crate::qa::Sha;
use rush_core::config::MovementParams;
use rush_core::input::InputCmd;
use rush_core::mapblob::MapView;
use rush_core::rules::{self, director, sf};
use rush_core::world::{self, pf, StepEvents, World, MAX_PLAYERS};

struct R<'a>(&'a [u8], usize);
impl R<'_> {
    fn take(&mut self, n: usize) -> &[u8] {
        let s = &self.0[self.1..self.1 + n];
        self.1 += n;
        s
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn bytes(&mut self) -> Vec<u8> {
        let n = self.u32() as usize;
        self.take(n).to_vec()
    }
}

/// The gate Worlds of a W3PV1 dump (the start World first) and its agent mask.
pub fn dump_worlds(d: &[u8]) -> (u16, Vec<Vec<u8>>) {
    let mut r = R(d, 0);
    assert_eq!(r.take(8), b"W3PV1\0\0\0", "magic");
    r.take(32);
    let mask = u16::from_le_bytes(r.take(2).try_into().unwrap());
    r.take(2);
    let mut v = vec![r.bytes()];
    while r.1 < d.len() {
        r.u32();
        r.take(24);
        r.take(1);
        let n = r.take(1)[0] as usize;
        r.take(n);
        v.push(r.bytes());
    }
    (mask, v)
}

pub fn decode(b: &[u8]) -> Box<World> {
    let mut w: Box<World> = Box::new(unsafe { std::mem::zeroed() });
    assert!(w.load_from(b), "World decodes");
    w
}

/// Blob index for the World's current map (deal ids 0..3, else the lobby), as the program loads it.
fn blob_of(w: &World) -> usize {
    let id = if w.round_index >= 1 { w.map_key } else { rush_core::deal::LOBBY };
    if (id as usize) < 4 {
        id as usize
    } else {
        4
    }
}

pub const MAP_FILES: [&str; 5] = ["BlockPartyDash", "GooTower", "StarScramble", "CrumbleShelf", "Lobby"];

pub fn load_blobs(dir: &std::path::Path) -> Vec<Vec<u8>> {
    MAP_FILES.iter().map(|f| std::fs::read(dir.join(format!("{f}.mapblob"))).expect("map blob")).collect()
}

/// The champion's pre-Final World: the first gate with director round 4.
pub fn pre_final(worlds: &[Vec<u8>]) -> Option<usize> {
    worlds.iter().position(|b| {
        let w = decode(b);
        w.dir.round == 4
    })
}

/// The champion: the best-placed AGENT of the recorded Final (the last gate's round result).
pub fn champion(last: &World) -> Option<(u8, u32, bool)> {
    let res = &last.round.result;
    (0..res.n as usize).map(|k| res.order[k]).find(|&s| last.players[s as usize].r.has(sf::AGENT)).map(|s| (s, last.players[s as usize].r.out_tick, last.players[s as usize].r.has(sf::OUT)))
}

/// Turns a pre-Final World into the Duel World: every seat non-BOT; with `flag`, `pf::DUEL` on the human slot
/// (FIN-04: the Final then ends when the human is out or at the timer).
pub fn duelize(w: &mut World, human: usize, flag: bool) {
    for p in w.players.iter_mut() {
        p.flags &= !pf::BOT;
    }
    if flag {
        w.players[human].flags |= pf::DUEL;
    }
}

#[derive(Debug, Default, Clone)]
pub struct Outcome {
    pub rush_tick: u32,
    pub rush_end: u32,
    pub end_tick: u32,
    pub timer_expired: bool,
    pub human_out: bool,
    pub human_out_tick: u32,
    pub dummies_in_play_at_end: u32,
    pub in_play_at_rush: u32,
    pub ticks: u32,
    pub slices: u64,
}

/// The human's command at `tick` for `script`: 0 = no input at all, 1 = a deterministic wander (stick + jumps).
fn human_cmd(script: u8, tick: u32) -> Option<InputCmd> {
    match script {
        0 => None,
        _ => {
            let k = (tick / 45) as i32;
            let dir = [(0, 100), (100, 0), (0, -100), (-100, 0), (70, 70), (-70, -70)][(k % 6) as usize];
            Some(InputCmd { move_x: dir.0 as i8, move_y: dir.1 as i8, buttons: tick.is_multiple_of(40) as u8, cam_yaw: 0 })
        }
    }
}

/// Runs the Duel Final from `pre` (already duelized) until the round ends (or `cap` ticks).
pub fn run_final(blobs: &[Vec<u8>], pre: &World, human: usize, script: u8, budget: u32, cap: u32) -> (Outcome, Box<World>) {
    let mut w = Box::new(*pre);
    let mut h = Sha;
    let params = MovementParams::default();
    let mut o = Outcome::default();
    for _ in 0..cap {
        if let Some(id) = director::needs_map(&w) {
            let k = if (id as usize) < 4 { id as usize } else { 4 };
            director::load_round(&mut w, &MapView::new(&blobs[k]).unwrap(), &mut h);
        }
        let v = MapView::new(&blobs[blob_of(&w)]).unwrap();
        let mut inputs = [None; MAX_PLAYERS];
        inputs[human] = human_cmd(script, w.tick + 1);
        let mut sc = rush_core::collide::Scene::new(v);
        let mut ev = StepEvents::default();
        let mut from = 0u8;
        let was_rush = w.round.phase == rules::phase::RUSH;
        loop {
            from = world::step_slice(&mut w, &inputs, &v, &params, &mut h, &mut ev, &mut sc, from, budget);
            o.slices += 1;
            if from == 0 {
                break;
            }
        }
        o.ticks += 1;
        if !was_rush && w.round.phase == rules::phase::RUSH {
            o.in_play_at_rush = (0..MAX_PLAYERS).filter(|&i| rules::timed::in_play(&w, i)).count() as u32;
        }
        if w.dir.round == 4 && w.round.has_result {
            break;
        }
    }
    o.rush_tick = w.round.rush_tick;
    o.rush_end = w.round.rush_end;
    o.end_tick = w.round.result.end_tick;
    o.timer_expired = w.round.timer_expired;
    let r = &w.players[human].r;
    o.human_out = r.has(sf::OUT);
    o.human_out_tick = r.out_tick;
    o.dummies_in_play_at_end = (0..MAX_PLAYERS).filter(|&i| i != human && rules::timed::in_play(&w, i)).count() as u32;
    (o, w)
}

pub fn cmd(args: &[String]) -> i32 {
    let dir = crate::arg(args, "--maps").map(std::path::PathBuf::from).unwrap_or_else(|| crate::repo_root().join("maps"));
    let budget: u32 = crate::arg(args, "--budget").and_then(|v| v.parse().ok()).unwrap_or(world::SLICE_WORK);
    let flag = !args.iter().any(|a| a == "--no-flag");
    let blobs = load_blobs(&dir);
    println!("duel-probe: pf::DUEL {}", if flag { "set on the human slot (FIN-04 rule)" } else { "not set (--no-flag: the pre-FIN-04 Duel World)" });
    let files: Vec<&String> = args.iter().skip(1).filter(|a| a.ends_with(".bin")).collect();
    let mut fails = 0;
    for f in files {
        let d = std::fs::read(f).expect("dump");
        let (mask, worlds) = dump_worlds(&d);
        let name = std::path::Path::new(f).file_name().unwrap().to_string_lossy().to_string();
        if std::env::var("PROBE_LIST").is_ok() {
            for (i, b) in worlds.iter().enumerate() {
                let w = decode(b);
                println!("  gate {i} tick {} dir.round {} dir.phase {} round.phase {} mode {} map {} alive {:012b}", w.tick, w.dir.round, w.dir.phase, w.round.phase, w.round.mode, w.map_key, w.dir.alive);
            }
        }
        let Some(k) = pre_final(&worlds) else {
            println!("{name}: no Final gate (skipped)");
            continue;
        };
        let last = decode(worlds.last().unwrap());
        let Some((champ, c_out_tick, c_out)) = champion(&last) else {
            println!("{name}: no agent in the Final result (skipped)");
            continue;
        };
        let mut pre = decode(&worlds[k]);
        let in_final: Vec<usize> = (0..MAX_PLAYERS).filter(|&i| pre.dir.alive >> i & 1 == 1).collect();
        let agents_in_final = in_final.iter().filter(|&&i| mask >> i & 1 == 1).count();
        let bots_before = (0..MAX_PLAYERS).filter(|&i| pre.players[i].is_bot()).count();
        duelize(&mut pre, champ as usize, flag);
        println!(
            "{name}: mask {mask:#05x}, pre-Final gate {k} tick {} (dir phase {}, round phase {}), Final seats {:?} ({} agent), champion slot {champ} (recorded: {} {}, Final end {} timer {}), BOT seats {} -> 0",
            pre.tick, pre.dir.phase, pre.round.phase, in_final, agents_in_final,
            if c_out { "out at tick" } else { "won, never out" }, if c_out { c_out_tick.to_string() } else { String::new() }, last.round.result.end_tick, last.round.result.timer_expired, bots_before
        );
        for script in [0u8, 1] {
            let (o, fw) = run_final(&blobs, &pre, champ as usize, script, budget, 30 * 400);
            let ok = o.human_out || o.timer_expired;
            let why = if o.timer_expired {
                "timer"
            } else if o.human_out && o.end_tick == o.human_out_tick {
                "the Final ended at the human's fall"
            } else if o.human_out {
                "human out; dummies outlasted, round ran on"
            } else {
                "EARLY END with the human in play"
            };
            println!(
                "  human {} : in play at RUSH {}, RUSH {}..{} ({} s timer), end {} ({:.1} s), human {} tick {}, dummies in play at end {}, slices {} ticks {} -> {} [{why}]",
                if script == 0 { "no-input" } else { "wander  " },
                o.in_play_at_rush, o.rush_tick, o.rush_end, (o.rush_end.saturating_sub(o.rush_tick)) / 30, o.end_tick,
                (o.end_tick.saturating_sub(o.rush_tick)) as f64 / 30.0, if o.human_out { "OUT" } else { "in" }, o.human_out_tick,
                o.dummies_in_play_at_end, o.slices, o.ticks, if ok { "PASS" } else { "FAIL" }
            );
            let ghost = last.round.result.end_tick;
            let douts: Vec<String> = in_final.iter().filter(|&&i| i != champ as usize).map(|&i| if fw.players[i].r.has(sf::OUT) { format!("{}", fw.players[i].r.out_tick) } else { "in".into() }).collect();
            println!(
                "    ghost result tick {ghost} ({:.1} s into RUSH); dummy out ticks {:?} (\"in\" = still in play when the Final ended){}",
                (ghost.saturating_sub(o.rush_tick)) as f64 / 30.0, douts,
                if !o.human_out && !o.timer_expired { format!("; the Final ended at {} with the human in play, {} ticks before the ghost tick", o.end_tick, ghost as i64 - o.end_tick as i64) } else { String::new() }
            );
            if !ok {
                fails += 1;
            }
        }
    }
    println!("duel-probe: {}", if fails == 0 { "PASS".to_string() } else { format!("{fails} FAIL") });
    (fails != 0) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `start_final` League World (seats 2, 5, 9 alive, all agents; as gated.rs `native_start_cfg`), duelized: the
    /// Final reaches RUSH with 3 seats in play and does not end at its first RUSH tick; the run is deterministic.
    #[test]
    fn duel_final_has_no_instant_end() {
        let blobs = load_blobs(&crate::repo_root().join("maps"));
        let v = MapView::new(&blobs[4]).unwrap();
        let mut w = Box::new(World::new(&v, 30));
        w.reset(&v, 30);
        let mut h = Sha;
        let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
        let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
        let rh = rush_core::transcript::roster_hash(&mut h, &e);
        director::start_final(&mut w, &v, &[9; 32], 12, &rh, 0x224, &[0; 12], &mut h);
        rush_core::bots::intent::set_league(&mut w, 0xFFF);
        duelize(&mut w, 9, false);
        assert!(w.players.iter().all(|p| !p.is_bot()));
        let (a, wa) = run_final(&blobs, &w, 9, 0, world::SLICE_WORK, 30 * 400);
        assert_eq!(a.in_play_at_rush, 3);
        assert!(a.end_tick > a.rush_tick + 30, "{a:?}");
        let (b, wb) = run_final(&blobs, &w, 9, 0, u32::MAX, 30 * 400);
        assert_eq!((a.end_tick, a.human_out_tick), (b.end_tick, b.human_out_tick));
        let (mut x, mut y) = ([0u8; 2048], [0u8; 2048]);
        let (nx, ny) = (wa.to_bytes(&mut x), wb.to_bytes(&mut y));
        assert_eq!(x[..nx], y[..ny], "budget 1000 = one-shot tick, byte for byte");
        // FIN-04: with pf::DUEL on the human the Final ends only when the human is out or at the timer
        let mut f = w.clone();
        f.players[9].flags |= pf::DUEL;
        let (c, wc) = run_final(&blobs, &f, 9, 0, world::SLICE_WORK, 30 * 400);
        assert!(c.human_out || c.timer_expired, "{c:?}");
        assert_eq!(c.end_tick, if c.timer_expired { c.rush_end } else { c.human_out_tick });
        assert!(wc.players[9].r.has(sf::OUT) || c.timer_expired);
    }
}

#[cfg(test)]
mod flag_zero {
    //! FIN-04 (a): `pf::DUEL` is 0 in every existing World, and the codec is untouched (decode → encode is the same
    //! bytes), so `to_bytes` / `hash()` of every existing World are unchanged.
    use super::*;
    use rush_core::vectors::*;

    fn no_duel(w: &World, what: &str) {
        assert!(w.players.iter().all(|p| p.flags & pf::DUEL == 0), "{what}: pf::DUEL set");
        assert_eq!(rules::timed::duel_slot(w), None, "{what}");
    }

    fn dumps(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
        let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "gz")).collect();
        v.sort();
        v.iter()
            .map(|p| {
                let o = std::process::Command::new("gunzip").arg("-c").arg(p).output().expect("gunzip");
                assert!(o.status.success());
                (p.file_name().unwrap().to_string_lossy().to_string(), o.stdout)
            })
            .collect()
    }

    /// Every gate World of the committed chain dumps (docs/proof/a3/p2/dumps; `DUEL_DUMPS` = another dump dir, e.g.
    /// the 15 of docs/proof/a7/p2/dumps).
    #[test]
    fn dump_worlds_have_no_duel_flag_and_same_bytes() {
        let dir = std::env::var("DUEL_DUMPS").map(std::path::PathBuf::from).unwrap_or_else(|_| crate::repo_root().join("docs/proof/a3/p2/dumps"));
        let ds = dumps(&dir);
        assert!(ds.len() >= 13, "{} dumps in {}", ds.len(), dir.display());
        let mut n = 0;
        for (name, d) in &ds {
            let (_, worlds) = dump_worlds(d);
            for (k, b) in worlds.iter().enumerate() {
                let w = decode(b);
                no_duel(&w, &format!("{name} gate {k}"));
                let mut out = [0u8; 2048];
                let m = w.to_bytes(&mut out);
                assert_eq!(&out[..m], &b[..], "{name} gate {k}: re-encoded bytes differ");
                n += 1;
            }
        }
        eprintln!("{} dumps, {n} gate Worlds: pf::DUEL 0, bytes identical", ds.len());
    }

    /// The end World of every case of the 6 World-carrying golden vector files (world, drops, intents × 4; the fx,
    /// collide, motor and hazard files carry no World), and every file's digest unchanged.
    #[test]
    fn vector_worlds_have_no_duel_flag() {
        let d = crate::repo_root().join("crates/rush-core/tests/vectors");
        let mut n = 0;
        for name in ["world_v1", "drops_v1", "intents_race_v1", "intents_survival_v1", "intents_skill_v1", "intents_final_v1"] {
            let f = crate::vectors_cmd::read(&d.join(format!("{name}.bin")));
            let v = MapView::new(&f.map).unwrap();
            let mut w = Box::new(World::new(&v, 30));
            let mut h = Fnv::default();
            let mut buf = [0u8; MAX_CASE];
            for i in 0..f.count {
                let len = match f.kind {
                    KIND_WORLD => world::vector_case(&mut w, &f.map, f.seed, i, &mut buf),
                    KIND_DROPS => world::drops_case(&mut w, &f.map, f.seed, i, &mut buf),
                    _ => rush_core::bots::intent::intents_case(&mut w, &f.map, f.seed, i, &mut buf),
                };
                h.bytes(&buf[..len]);
                no_duel(&w, &format!("{name} case {i}"));
                n += 1;
            }
            assert_eq!(h.0, f.digest, "{name}: digest");
        }
        eprintln!("{n} vector case Worlds: pf::DUEL 0, digests unchanged");
    }
}
