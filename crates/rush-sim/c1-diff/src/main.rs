//! C1 differential harness: the pre-C1 rush-core (`rush_core_old`, commit 54ea903, built from `git archive` by
//! `run.sh`) against the working rush-core (`rush_core`), natively, on the same inputs.
//!
//! ```text
//! c1-diff matches <first> <last>   full League matches with a random intent set at every beat (random agent
//!                                  roster, random Chaos Drops), both engines stepped with step_slice(SLICE_WORK);
//!                                  the World hash is compared at every slice boundary (and `next`) and every tick
//! c1-diff dumps <files…>           replay W3PV1 gated dumps (docs/proof/a3/**): every gate's chain World must equal
//!                                  both engines' World
//! c1-diff fuzz <cases> <seed>      hazard_at runs (one path check's probe sequence) / ball_near / best_route on
//!                                  every map, random arguments, old vs new (results, work spent, probes left)
//! ```
//! Exit code 0 = no difference.

use std::process::exit;

const MAP_FILES: [&str; 6] = ["BlockPartyDash", "GooTower", "StarScramble", "CrumbleShelf", "Lobby", "Sandbox"];

struct Sha;
impl rush_core::world::Hasher for Sha {
    fn sha256(&mut self, parts: &[&[u8]]) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        for p in parts {
            h.update(p);
        }
        h.finalize().into()
    }
}
impl rush_core_old::world::Hasher for Sha {
    fn sha256(&mut self, parts: &[&[u8]]) -> [u8; 32] {
        <Sha as rush_core::world::Hasher>::sha256(self, parts)
    }
}

/// splitmix64 (the harness's own randomness; identical inputs go to both engines).
struct R(u64);
impl R {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % ((hi - lo + 1) as u64)) as i64
    }
}

/// One engine (the same code for both crates).
macro_rules! engine {
    ($m:ident, $rc:ident) => {
        #[allow(dead_code)]
        mod $m {
            use super::Sha;
            use $rc as rc;
            use rc::collide::Scene;
            use rc::config::MovementParams;
            use rc::mapblob::MapView;
            use rc::world::{self, StepEvents, World, MAX_PLAYERS};

            pub type W = Box<World>;

            pub fn blob_of(w: &World) -> usize {
                let id = if w.round_index >= 1 { w.map_key } else { rc::deal::LOBBY };
                if (id as usize) < 4 {
                    id as usize
                } else {
                    4
                }
            }

            /// The gated / Arena start (`native_start_cfg` in gated.rs): agents in `mask` are tier GOOD, League on.
            pub fn new_match(blobs: &[Vec<u8>], seed: &[u8; 32], mask: u16, final_alive: u16) -> W {
                let v = MapView::new(&blobs[4]).unwrap();
                let mut w = Box::new(World::new(&v, 30));
                w.reset(&v, 30);
                let mut h = Sha;
                let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
                let e: Vec<rc::transcript::RosterEntry> = (0..12).map(|s| rc::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
                let rh = rc::transcript::roster_hash(&mut h, &e);
                if final_alive == 0 {
                    rc::rules::director::start_match(&mut w, &v, seed, 12, &rh, &mut h);
                } else {
                    rc::rules::director::start_final(&mut w, &v, seed, 12, &rh, final_alive, &[0; 12], &mut h);
                }
                for s in 0..12 {
                    if mask >> s & 1 == 1 {
                        w.players[s].bot.tier = rc::bots::tier::GOOD;
                    }
                }
                rc::bots::intent::set_league(&mut w, mask);
                w
            }

            pub fn from_bytes(b: &[u8]) -> W {
                Box::new(World::from_bytes(b).expect("world bytes"))
            }

            pub fn bytes(w: &World) -> Vec<u8> {
                let mut b = [0u8; 2048];
                let n = w.to_bytes(&mut b);
                b[..n].to_vec()
            }

            pub fn load_if_needed(w: &mut World, blobs: &[Vec<u8>]) {
                if let Some(id) = rc::rules::director::needs_map(w) {
                    let k = if (id as usize) < 4 { id as usize } else { 4 };
                    let v = MapView::new(&blobs[k]).unwrap();
                    rc::rules::director::load_round(w, &v, &mut Sha);
                }
            }

            pub fn set_intents(w: &mut World, it: &[[u8; 2]; 12]) {
                for s in 0..MAX_PLAYERS {
                    w.intents[s] = rc::bots::intent::Intent::from_bytes(it[s]);
                }
            }

            /// `set_intent` (validity-checked) per seat; returns the accepted mask.
            pub fn set_intents_checked(w: &mut World, it: &[[u8; 2]; 12], mask: u16) -> u16 {
                let mut ok = 0;
                for s in 0..MAX_PLAYERS {
                    if mask >> s & 1 == 1 && rc::bots::intent::set_intent(w, s, rc::bots::intent::Intent::from_bytes(it[s])) {
                        ok |= 1 << s;
                    }
                }
                ok
            }

            pub fn enqueue_drops(w: &mut World, drops: &[u8], cut: usize) {
                let trigger = w.tick + 1 + rc::drops::TELEGRAPH;
                let mut i = rc::drops::queued(&w.drop_queue);
                while i < cut.min(drops.len()) {
                    let arg = rc::drops::arg_for(w.hazard_seed, i as u8, drops[i]);
                    if !rc::drops::enqueue(&mut w.drop_queue, drops[i], arg, trigger) {
                        break;
                    }
                    i += 1;
                }
            }

            /// One `step_slice`; returns (next, work).
            pub fn slice(w: &mut World, blobs: &[Vec<u8>], from: u8, budget: u32) -> (u8, u32, u32) {
                let v = MapView::new(&blobs[blob_of(w)]).unwrap();
                let mut sc = Scene::new(v);
                let mut ev = StepEvents::default();
                let next = world::step_slice(w, &[None; MAX_PLAYERS], &v, &MovementParams::default(), &mut Sha, &mut ev, &mut sc, from, budget);
                (next, sc.work.get(), ev.capped as u32)
            }

            pub fn done(w: &World) -> bool {
                w.dir.phase >= rc::rules::director::phase::DONE
            }

            pub fn hash(w: &World) -> u64 {
                w.hash()
            }

            /// A posed scene of `w`'s current tick (as a slice poses it), then `f` on it.
            pub fn with_scene<T>(w: &World, blob: &[u8], f: impl FnOnce(&World, &MapView, &Scene) -> T) -> T {
                let v = MapView::new(blob).unwrap();
                let cfg = w.motor_config(&MovementParams::default());
                let mut sc = Scene::new(v);
                world::pose_scene_into(&mut sc, w, &v, &cfg, w.tick);
                f(w, &v, &sc)
            }

            pub fn hazard_seq(w: &World, v: &MapView, sc: &Scene, slot: usize, probes: &[[i32; 6]], out: &mut [bool]) -> (u32, u16) {
                let w0 = sc.work.get();
                let (_, left) = rc::bots::diag::hazard_seq(w, v, sc, slot, probes, out);
                (sc.work.get() - w0, left)
            }

            pub fn ball_near(w: &World, v: &MapView, sc: &Scene, slot: usize, p: [i32; 3], t60: i64, margin: i32) -> bool {
                rc::bots::diag::ball_near(w, v, sc, slot, p[0], p[1], p[2], t60, margin)
            }

            pub fn best_route(w: &World, v: &MapView, sc: &Scene, slot: usize, intent: [u8; 2], section: i32, pref: u8) -> u8 {
                rc::bots::diag::best_route(w, v, sc, slot, intent, section, pref)
            }

            /// A League round on map `k` (blob index), all 12 bots, in RUSH: the fuzz worlds.
            pub fn round_world(blobs: &[Vec<u8>], k: usize, seed: u64) -> W {
                let v = MapView::new(&blobs[k]).unwrap();
                let mut w = Box::new(World::new(&v, 30));
                w.hazard_seed = seed;
                for s in 0..MAX_PLAYERS {
                    w.add_player(&v, s, true);
                }
                let mut ev = StepEvents::default();
                let m = v.mode() as u8;
                if m != rc::mapblob::mode::SANDBOX && m != rc::mapblob::mode::LOBBY {
                    rc::rules::begin_round(&mut w, &v, 0, 0, 0xFFF, rc::rules::ROUND_INTRO_30, rc::rules::ROUND_COUNTDOWN_30, &mut ev);
                }
                w
            }

            pub fn step_ticks(w: &mut World, blob: &[u8], n: u32) {
                let v = MapView::new(blob).unwrap();
                let mut ev = StepEvents::default();
                for _ in 0..n {
                    ev.n = 0;
                    world::step(w, &[None; MAX_PLAYERS], &v, &MovementParams::default(), &mut rc::world::NoHasher, &mut ev);
                }
            }

            pub fn usable(w: &World, v: &MapView, sc: &Scene, slot: usize, i: usize) -> bool {
                rc::bots::diag::usable(w, v, sc, slot, i)
            }

            /// [vals] = start xyz, end xyz, radius, speed, period, phase16 (a RollingBallDef), then one lane test.
            pub fn ball_lane(d: [i32; 10], p: [i32; 3], t60: i64, reach: i64) -> bool {
                let def = rc::hazards::defs::RollingBallDef { start_x: d[0], start_y: d[1], start_z: d[2], end_x: d[3], end_y: d[4], end_z: d[5], radius: d[6], speed_mm_s: d[7], period_ticks: d[8], phase16: d[9], ..Default::default() };
                let bk = rc::hazards::BallK::of(&def);
                rc::bots::diag::ball_lane(&bk, p[0], p[1], p[2], t60, reach)
            }

            pub fn sweeper(d: [i32; 7], t60: i64, f: [i32; 3], r: i32, h: i32) -> Option<[i32; 2]> {
                let def = rc::hazards::defs::SweeperDef { pivot_x: d[0], pivot_y: d[1], pivot_z: d[2], arm: d[3], bar_radius: d[4], bar_height: d[5], period_ticks: 90, tangential: d[6], ..Default::default() };
                rc::hazards::sweeper_contact(&def, t60, rc::vec::IVec3::new(f[0], f[1], f[2]), r, h)
            }

            pub fn mallet(d: [i32; 8], t60: i64, f: [i32; 3], r: i32, h: i32) -> Option<[i32; 2]> {
                let def = rc::hazards::defs::MalletDef { pivot_x: d[0], pivot_y: d[1], pivot_z: d[2], swing_axis: d[3], arm: d[4], head_radius: d[5], head_half_width: d[6], amplitude_phase16: d[7], period_ticks: 75, ..Default::default() };
                rc::hazards::mallet_contact(&def, t60, rc::vec::IVec3::new(f[0], f[1], f[2]), r, h)
            }

            pub fn in_rush(w: &World) -> bool {
                w.round.phase == rc::rules::phase::RUSH
            }
        }
    };
}

engine!(new, rush_core);
engine!(old, rush_core_old);

fn blobs(root: &std::path::Path) -> Vec<Vec<u8>> {
    let mut v: Vec<Vec<u8>> = MAP_FILES.iter().map(|f| std::fs::read(root.join(format!("maps/{f}.mapblob"))).unwrap()).collect();
    // EXTRA_MAP (fuzz only): BlockPartyDash with every gate door closed for good (mode 0, open 10 ticks), so
    // `usable` is false for every route through a door (no shipped map has such a door)
    if let Ok(p) = std::env::var("EXTRA_MAP") {
        v.push(std::fs::read(p).unwrap());
    }
    v
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = std::path::PathBuf::from(std::env::var("REPO").expect("REPO = the repository root"));
    let b = blobs(&root);
    let code = match args.first().map(|s| s.as_str()) {
        Some("matches") => matches(&b, args[1].parse().unwrap(), args[2].parse().unwrap()),
        Some("dumps") => dumps(&b, &args[1..]),
        Some("fuzz") => fuzz(&b, args[1].parse().unwrap(), args[2].parse().unwrap()),
        _ => {
            eprintln!("usage: c1-diff matches <a> <b> | dumps <files…> | fuzz <cases> <seed>");
            2
        }
    };
    exit(code);
}

/// Full matches, intents re-drawn at every beat, compared at every slice boundary.
fn matches(b: &[Vec<u8>], first: u64, last: u64) -> i32 {
    use rush_core::bots::intent::{self, BeatMark};
    let mut bad = 0;
    let (mut t_ticks, mut t_slices, mut t_beats, mut t_set, mut t_capped) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for seed in first..=last {
        let mut r = R(seed ^ 0xC1D1_FF00);
        let mut s32 = [0u8; 32];
        for k in 0..4 {
            s32[k * 8..k * 8 + 8].copy_from_slice(&r.next().to_le_bytes());
        }
        // roster: all 12 agents, 6 agents, or a random mask (League on in every case with an agent)
        let mask: u16 = match seed % 3 {
            0 => 0xFFF,
            1 => 0x03F,
            _ => (r.next() as u16 & 0xFFF) | 1,
        };
        // every 4th match is a gated Final (start_final with 3 alive)
        let final_alive: u16 = if seed % 4 == 3 { (1 << (seed % 12)) | (1 << ((seed + 4) % 12)) | (1 << ((seed + 8) % 12)) } else { 0 };
        let mut a = new::new_match(b, &s32, mask, final_alive);
        let mut o = old::new_match(b, &s32, mask, final_alive);
        if new::bytes(&a) != old::bytes(&o) {
            println!("seed {seed}: start Worlds differ");
            bad += 1;
            continue;
        }
        let mut mark: Option<BeatMark> = None;
        let mut drops: Vec<u8> = Vec::new();
        let mut cut = 0usize;
        let (mut ticks, mut slices, mut beats, mut set, mut capped) = (0u64, 0u64, 0u64, 0u64, 0u64);
        let mut ok = true;
        let mut beat_first = false;
        'm: for _ in 0..30 * 1500 {
            new::load_if_needed(&mut a, b);
            old::load_if_needed(&mut o, b);
            let v = rush_core::mapblob::MapView::new(&b[new::blob_of(&a)]).unwrap();
            let rush = new::in_rush(&a);
            if rush && mark.as_ref().is_none_or(|m| intent::beat_boundary(&a, &v, m)) {
                // a new beat: random intents for the agent seats (some invalid: they fall back to AUTO, as on chain)
                let mut it = [[0u8, 0xFF]; 12];
                let mut rr = rush_core::vectors::Rng(r.next());
                for s in 0..12 {
                    if mask >> s & 1 == 1 {
                        it[s] = intent::random_intent(&a, s, &mut rr).to_bytes();
                        if r.next() % 16 == 0 {
                            it[s] = [(r.next() % 24) as u8, (r.next() % 256) as u8]; // anything, valid or not
                        }
                    }
                }
                let acc = new::set_intents_checked(&mut a, &it, mask);
                let acc_o = old::set_intents_checked(&mut o, &it, mask);
                if acc != acc_o {
                    println!("seed {seed}: set_intent differs at tick {}", a.tick);
                    ok = false;
                    break;
                }
                set += acc.count_ones() as u64;
                // Chaos Drops: now and then buy one (random kind), queued at this beat's first tick as the program does
                if r.next() % 3 == 0 {
                    drops.push(1 + (r.next() % 4) as u8);
                    cut = drops.len();
                }
                mark = Some(BeatMark::at(&a, &v));
                beats += 1;
                beat_first = true;
            } else if !rush && mark.is_some() {
                mark = None;
            }
            if beat_first {
                new::enqueue_drops(&mut a, &drops, cut);
                old::enqueue_drops(&mut o, &drops, cut);
                beat_first = false;
            }
            let mut from = 0u8;
            loop {
                let (na, wa, ca) = new::slice(&mut a, b, from, rush_core::world::SLICE_WORK);
                let (no, wo, co) = old::slice(&mut o, b, from, rush_core::world::SLICE_WORK);
                slices += 1;
                capped += ca as u64;
                if na != no || wa != wo || ca != co || new::hash(&a) != old::hash(&o) {
                    println!("seed {seed}: DIFF at tick {} from {from}: next {na}/{no} work {wa}/{wo} capped {ca}/{co} hash {:016x}/{:016x}", a.tick, new::hash(&a), old::hash(&o));
                    ok = false;
                    break 'm;
                }
                from = na;
                if from == 0 {
                    break;
                }
            }
            ticks += 1;
            if new::bytes(&a) != old::bytes(&o) {
                println!("seed {seed}: World bytes differ at tick {}", a.tick);
                ok = false;
                break;
            }
            if new::done(&a) {
                break;
            }
        }
        println!(
            "match seed {seed} mask {mask:03x}{}: {ticks} ticks, {slices} slices, {beats} beats, {set} intents set, {} drops, {capped} capped steps, champion {}, hash {:016x}: {}",
            if final_alive != 0 { format!(" final {final_alive:03x}") } else { String::new() },
            drops.len(),
            a.dir.champion,
            new::hash(&a),
            if ok { "IDENTICAL" } else { "DIFFERENT" }
        );
        if !ok || !new::done(&a) {
            bad += 1;
        }
        t_ticks += ticks;
        t_slices += slices;
        t_beats += beats;
        t_set += set;
        t_capped += capped;
    }
    println!("matches {first}..={last}: {} matches, {t_ticks} ticks, {t_slices} slice boundaries, {t_beats} beats, {t_set} intents set, {t_capped} capped steps compared; {bad} different or unfinished", last - first + 1);
    if bad == 0 {
        0
    } else {
        1
    }
}

struct Rd<'a>(&'a [u8], usize);
impl Rd<'_> {
    fn take(&mut self, n: usize) -> &[u8] {
        let s = &self.0[self.1..self.1 + n];
        self.1 += n;
        s
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take(2).try_into().unwrap())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn bytes(&mut self) -> Vec<u8> {
        let n = self.u32() as usize;
        self.take(n).to_vec()
    }
}

/// W3PV1 dumps: start World, then per beat (start tick, applied records, drop cut, purchases, the chain World at the
/// next gate). Each beat runs as `native_beat` (gated.rs) on both engines.
fn dumps(b: &[Vec<u8>], files: &[String]) -> i32 {
    use rush_core::bots::intent::{beat_boundary, BeatMark};
    let mut bad = 0;
    let mut total = 0u64;
    for f in files {
        let d = std::fs::read(f).unwrap();
        let mut rd = Rd(&d, 0);
        assert_eq!(rd.take(8), b"W3PV1\0\0\0", "{f}: magic");
        let seed: [u8; 32] = rd.take(32).try_into().unwrap();
        let mask = rd.u16();
        let fa = rd.u16();
        let start = rd.bytes();
        let mut a = new::new_match(b, &seed, mask, fa);
        let mut o = old::new_match(b, &seed, mask, fa);
        let mut err: Option<String> = None;
        if new::bytes(&a) != start || old::bytes(&o) != start {
            err = Some("start World".into());
        }
        let mut gates = 0u64;
        while err.is_none() && rd.1 < d.len() {
            let st = rd.u32();
            let rec: Vec<u8> = rd.take(24).to_vec();
            let cut = rd.take(1)[0] as usize;
            let n = rd.take(1)[0] as usize;
            let kinds = rd.take(n).to_vec();
            let gate = rd.bytes();
            if a.tick != st {
                err = Some(format!("gate {gates}: start tick {} vs {st}", a.tick));
                break;
            }
            let it: [[u8; 2]; 12] = core::array::from_fn(|s| [rec[2 * s], rec[2 * s + 1]]);
            new::set_intents(&mut a, &it);
            old::set_intents(&mut o, &it);
            let mk = BeatMark::at(&a, &rush_core::mapblob::MapView::new(&b[new::blob_of(&a)]).unwrap());
            let first = a.tick;
            let mut ticks = 0;
            loop {
                new::load_if_needed(&mut a, b);
                old::load_if_needed(&mut o, b);
                if a.tick == first {
                    new::enqueue_drops(&mut a, &kinds, cut);
                    old::enqueue_drops(&mut o, &kinds, cut);
                }
                let mut from = 0u8;
                loop {
                    let (na, _, _) = new::slice(&mut a, b, from, rush_core::world::SLICE_WORK);
                    let (no, _, _) = old::slice(&mut o, b, from, rush_core::world::SLICE_WORK);
                    if na != no || new::hash(&a) != old::hash(&o) {
                        err = Some(format!("gate {gates}: old ≠ new at tick {} from {from}", a.tick));
                        break;
                    }
                    from = na;
                    if from == 0 {
                        break;
                    }
                }
                if err.is_some() {
                    break;
                }
                ticks += 1;
                let v = rush_core::mapblob::MapView::new(&b[new::blob_of(&a)]).unwrap();
                if new::done(&a) || beat_boundary(&a, &v, &mk) {
                    break;
                }
                assert!(ticks <= 240);
            }
            if err.is_none() && (new::bytes(&a) != gate || old::bytes(&o) != gate) {
                err = Some(format!("gate {gates}: World ≠ the chain's (tick {})", a.tick));
            }
            gates += 1;
        }
        total += gates;
        match err {
            None => println!("{f}: new = old = chain at the start + {gates} gates; DONE at tick {}, champion {}, hash {:016x}", a.tick, a.dir.champion, new::hash(&a)),
            Some(e) => {
                bad += 1;
                println!("{f}: MISMATCH {e}");
            }
        }
    }
    println!("dumps: {} files, {total} gates, {bad} mismatches", files.len());
    if bad == 0 {
        0
    } else {
        1
    }
}

/// Old vs new on random arguments, per map: `hazard_seq` (one path check's probes sharing the defs memo: results,
/// work, probes left), `ball_near`, `best_route`. Positions are drawn around the map's hazards and waypoints (near
/// misses) and anywhere on the map.
fn fuzz(b: &[Vec<u8>], cases: u64, seed: u64) -> i32 {
    let bad = 0u64;
    let mut bad = bad + extremes(cases.max(1), seed);
    for k in 0..b.len() {
        let name = if k < MAP_FILES.len() { MAP_FILES[k] } else { "BlockPartyDash-doors-closed" };
        let mut r = R(seed ^ (k as u64) << 40);
        let v = rush_core::mapblob::MapView::new(&b[k]).unwrap();
        // points of interest: hazard pivots / lane ends, route waypoints, spawns
        let mut poi: Vec<[i32; 3]> = Vec::new();
        {
            use rush_core::hazards::defs::HazardType;
            let w = new::round_world(b, k, 1);
            let hz = w.hazards(&v);
            for i in 0..hz.count(HazardType::SpinnerBar) {
                let d = hz.sweeper(i);
                poi.push([d.pivot_x, d.pivot_y + d.bar_height - 900, d.pivot_z]);
            }
            for i in 0..hz.count(HazardType::MalletSwing) {
                let d = hz.mallet(i);
                poi.push([d.pivot_x, d.pivot_y - d.arm, d.pivot_z]);
            }
            for i in 0..hz.count(HazardType::RollingBall) {
                let d = hz.ball(i);
                poi.push([d.start_x, d.start_y - 500, d.start_z]);
                poi.push([d.end_x, d.end_y - 500, d.end_z]);
                poi.push([(d.start_x + d.end_x) / 2, (d.start_y + d.end_y) / 2 - 500, (d.start_z + d.end_z) / 2]);
            }
            let nw = v.bot_words();
            let mut i = 3;
            while i + 2 < nw && poi.len() < 4000 {
                poi.push([v.bot_word(i), v.bot_word(i + 1), v.bot_word(i + 2)]);
                i += 6 * 7;
            }
            for s in 0..12 {
                let (p, _) = v.spawn(s);
                poi.push([p.x, p.y, p.z]);
            }
        }
        let (mut nh, mut nb, mut nr, mut hits, mut balls, mut routes_set) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let (mut nus, mut unusable) = (0u64, 0u64);
        let mut wn = new::round_world(b, k, 0x5EED ^ k as u64);
        let blob = &b[k];
        let mut batch = 0u64;
        while nh < cases || nb < cases || nr < cases {
            // a new hazard time every batch: step the world a few ticks (positions, bot states and phases move)
            new::step_ticks(&mut wn, blob, 1 + (r.next() % 37) as u32);
            batch += 1;
            // random bot states for best_route (route, section, positions) on a copy, as bytes to both engines
            let mut w = wn.clone();
            for s in 0..12 {
                if r.next() % 2 == 0 {
                    let p = poi[(r.next() % poi.len() as u64) as usize];
                    w.players[s].m.pos = rush_core::vec::IVec3::new(p[0] + r.range(-4000, 4000) as i32, p[1] + r.range(-800, 800) as i32, p[2] + r.range(-4000, 4000) as i32);
                }
                if r.next() % 2 == 0 {
                    w.players[s].bot.route = if r.next() % 8 == 0 { 255 } else { (r.next() % 30) as u8 };
                }
            }
            let bytes = new::bytes(&w);
            let wn2 = new::from_bytes(&bytes);
            let wo2 = old::from_bytes(&bytes);
            let per = 2000u64;
            let mut probes: Vec<[i32; 6]> = Vec::with_capacity(128);
            new::with_scene(&wn2, blob, |w1, v1, s1| {
                old::with_scene(&wo2, blob, |w2, v2, s2| {
                    let mut j = 0;
                    while j < per {
                        let slot = (r.next() % 12) as usize;
                        // hazard_at: a path check of 1..128 probes (past BOT_PROBES = 96 they report clear)
                        if nh < cases {
                            probes.clear();
                            let np = 1 + (r.next() % 128) as usize;
                            let base = poi[(r.next() % poi.len() as u64) as usize];
                            let spread = [300, 1500, 6000, 30000][(r.next() % 4) as usize];
                            for _ in 0..np {
                                probes.push([
                                    base[0] + r.range(-spread, spread) as i32,
                                    base[1] + r.range(-spread / 2, spread / 2) as i32,
                                    base[2] + r.range(-spread, spread) as i32,
                                    r.range(-4, 220) as i32,
                                    r.range(200, 900) as i32,
                                    r.range(0, 400) as i32,
                                ]);
                            }
                            // the meter: random work already spent and a random cap (the BOT_WORK cut-off in a probe run)
                            let w0 = r.range(0, 1500) as u32;
                            let cap = if r.next() % 3 == 0 { u32::MAX } else { w0 + r.range(0, 1400) as u32 };
                            s1.work.set(w0);
                            s1.work_cap.set(cap);
                            s2.work.set(w0);
                            s2.work_cap.set(cap);
                            let mut o1 = vec![false; np];
                            let mut o2 = vec![false; np];
                            let a = new::hazard_seq(w1, v1, s1, slot, &probes, &mut o1);
                            let c = old::hazard_seq(w2, v2, s2, slot, &probes, &mut o2);
                            if a != c || o1 != o2 {
                                bad += 1;
                                if bad < 10 {
                                    println!("{name}: hazard_seq differs (batch {batch}, slot {slot}): {a:?} vs {c:?}, first probe {:?}", probes[0]);
                                }
                            }
                            hits += o1.iter().filter(|x| **x).count() as u64;
                            nh += np as u64;
                        }
                        if nb < cases {
                            let base = poi[(r.next() % poi.len() as u64) as usize];
                            let spread = [500, 3000, 20000][(r.next() % 3) as usize];
                            let p = [base[0] + r.range(-spread, spread) as i32, base[1] + r.range(-spread / 2, spread / 2) as i32, base[2] + r.range(-spread, spread) as i32];
                            let t60 = w1.t60(w1.tick) + r.range(-20, 500);
                            let m = r.range(-50, 400) as i32;
                            let x = new::ball_near(w1, v1, s1, slot, p, t60, m);
                            let y = old::ball_near(w2, v2, s2, slot, p, t60, m);
                            if x != y {
                                bad += 1;
                                if bad < 10 {
                                    println!("{name}: ball_near differs at {p:?} t60 {t60} margin {m}: {x} vs {y}");
                                }
                            }
                            balls += x as u64;
                            nb += 1;
                        }
                        if j == 0 {
                            for i in 0..64 {
                                let (x, y) = (new::usable(w1, v1, s1, slot, i), old::usable(w2, v2, s2, slot, i));
                                if x != y {
                                    bad += 1;
                                    println!("{name}: usable({i}) differs: {x} vs {y}");
                                }
                                if i < v1.bot_word(0).max(0) as usize {
                                    nus += 1;
                                    unusable += (!x) as u64;
                                }
                            }
                        }
                        if nr < cases && j % 4 == 0 {
                            let section = r.range(-1, 6) as i32;
                            let pref = (r.next() % 5) as u8;
                            let intent = [(r.next() % 24) as u8, (r.next() % 14) as u8];
                            let x = new::best_route(w1, v1, s1, slot, intent, section, pref);
                            let y = old::best_route(w2, v2, s2, slot, intent, section, pref);
                            if x != y {
                                bad += 1;
                                if bad < 10 {
                                    println!("{name}: best_route differs (section {section} pref {pref} intent {intent:?} slot {slot}): {x} vs {y}");
                                }
                            }
                            routes_set += (x != 255) as u64;
                            nr += 1;
                        }
                        j += 1;
                    }
                })
            });
        }
        println!("{name}: hazard_at {nh} probes ({hits} hit) in path-check runs, ball_near {nb} ({balls} near), best_route {nr} ({routes_set} picked a route), usable {nus} route checks ({unusable} unusable); batches {batch}");
    }
    println!("fuzz: {bad} differences");
    if bad == 0 {
        0
    } else {
        1
    }
}

/// Old vs new on extreme arguments (arms, radii, coordinates around `CULL_LIM` = 2^29 and the i32 limits):
/// `sweeper_contact`, `mallet_contact` and one `ball_near` lane. Equal values, or both panic (this build has
/// overflow checks on: an overflow in the full test panics in both).
fn extremes(cases: u64, seed: u64) -> u64 {
    let mut r = R(seed ^ 0xE47E);
    let mags = [0i64, 1, 300, 5_000, 40_000, 1 << 20, (1 << 29) - 1, 1 << 29, (1 << 29) + 1, 1 << 30, 1_100_000_000, 2_000_000_000, i32::MAX as i64];
    let pick = |r: &mut R| -> i32 {
        let m = mags[(r.next() % mags.len() as u64) as usize] + r.range(-3, 3);
        let v = m.clamp(0, i32::MAX as i64) as i32;
        if r.next() % 2 == 0 { v } else { -v }
    };
    std::panic::set_hook(Box::new(|_| {}));
    let (mut bad, mut same, mut panics, mut hits) = (0u64, 0u64, 0u64, 0u64);
    let mut cmp = |a: std::thread::Result<String>, b: std::thread::Result<String>, what: &str| match (a, b) {
        (Ok(x), Ok(y)) if x == y => {
            same += 1;
            hits += (x.starts_with("Some") || x == "true") as u64;
        }
        (Err(_), Err(_)) => panics += 1,
        (x, y) => {
            bad += 1;
            if bad < 10 {
                println!("extremes: {what} differs: {:?} vs {:?}", x.ok(), y.ok());
            }
        }
    };
    use std::panic::catch_unwind as cu;
    for _ in 0..cases {
        let f = [pick(&mut r), pick(&mut r), pick(&mut r)];
        let (rr, h) = (pick(&mut r).abs(), pick(&mut r).abs());
        let t = r.range(-100, 4000);
        let sw = [pick(&mut r), pick(&mut r), pick(&mut r), pick(&mut r).abs(), pick(&mut r).abs(), pick(&mut r), (r.next() % 2) as i32];
        cmp(cu(|| format!("{:?}", new::sweeper(sw, t, f, rr, h))), cu(|| format!("{:?}", old::sweeper(sw, t, f, rr, h))), "sweeper");
        let ml = [pick(&mut r), pick(&mut r), pick(&mut r), (r.next() % 2) as i32, pick(&mut r), pick(&mut r).abs(), pick(&mut r), r.range(0, 16000) as i32];
        cmp(cu(|| format!("{:?}", new::mallet(ml, t, f, rr, h))), cu(|| format!("{:?}", old::mallet(ml, t, f, rr, h))), "mallet");
        let bd = [pick(&mut r), pick(&mut r), pick(&mut r), pick(&mut r), pick(&mut r), pick(&mut r), pick(&mut r).abs(), r.range(1, 40_000) as i32, r.range(1, 400) as i32, r.range(0, 65535) as i32];
        let reach = pick(&mut r) as i64;
        cmp(cu(|| format!("{}", new::ball_lane(bd, f, t, reach))), cu(|| format!("{}", old::ball_lane(bd, f, t, reach))), "ball lane");
    }
    drop(cmp);
    let _ = std::panic::take_hook();
    println!("extremes: {} cases x 3 (sweeper, mallet, ball lane): {same} equal ({hits} contacts), {panics} both panic, {bad} differ", cases);
    bad
}
