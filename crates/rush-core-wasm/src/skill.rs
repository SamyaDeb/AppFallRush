// Agent-skill harness exports (feature `skill`, never in the shipped rush_core.wasm; `skills/fall-rush-agent/`).
//
// A whole Arena match stepped exactly as the gateway's preview steps it (services/arena-gateway/src/sim.rs):
//   - setup = `Sim::new_match`: World::new + reset on the lobby at the movement rate, every slot a bot with roster id
//     "bot:<slot>", `director::start_match(seed, 12)` (or `start_final` for `rounds: final_only`), agent slots tier
//     GOOD, `set_league(agent_mask)`;
//   - a tick = `Sim::tick`: the director's map load at part 0, the beat's intent records set raw into `w.intents`,
//     then `world::step_slice` from part 0 until it returns 0 with a fresh `Scene` per call (budget 6000);
//   - a beat = `Sim::gate` (live = agent ∧ alive ∧ simulates in RUSH; a revealed intent if `intent_valid` on the gate
//     World, else AUTO) + `Sim::run_beat` (BeatMark now, ticks until `beat_boundary` or DONE).
// No Chaos Drops (the harness never buys any; the gateway's `ingest_drops` with an empty cut is a no-op).
// Facts for the local StateView (`rs_view`) mirror services/arena-gateway/src/view.rs; slots, not ids (the JS side
// names the seats).
//
//   rs_map(ptr, len) -> i32                      registers a map blob, like one file of MapSet::load (call in sorted path order). 0 / −1
//   rs_new(seed_ptr, agent_mask, final_alive) -> i32   a match handle (final_alive < 0 = the full match), −1 no maps
//   rs_free(h)
//   rs_valid(h, slot, code, arg) -> i32          `intent_valid` on the World now (1 / 0)
//   rs_live(h, agent_mask) -> u32                the seats that decide this beat (`Sim::live_mask`)
//   rs_gate(h, agent_mask, ptr) -> u32           `Sim::gate`: 12 × 2 B revealed (code 0xFF = not revealed) → records
//                                                set; returns the auto mask
//   rs_records(h, out) -> i32                    writes the 12 × 2 B records in force
//   rs_run_beat(h) -> u32                        `Sim::run_beat`; the ticks run
//   rs_hash(h) -> u64 · rs_done(h) -> i32 · rs_tick(h) -> u32
//   rs_view(h, slot, out, cap) -> u32            JSON facts for `slot` (bytes written; 0 if it does not fit)
use rush_core::bots::intent::{self, BeatMark, Intent};
use rush_core::collide::Scene;
use rush_core::config::MovementParams;
use rush_core::mapblob::{mode, MapView};
use rush_core::rules::{self, director, sf};
use rush_core::world::{self, StepEvents, World, MAX_PLAYERS};
use std::fmt::Write;

use crate::{slice, Sha};

const SLICE_BUDGET: u32 = 6000;
const BEAT_TICK_CAP: u32 = 30 * 60;

struct Arena {
    w: World,
    records: [[u8; 2]; MAX_PLAYERS],
}

/// services/arena-gateway/src/sim.rs `MapSet`: every registered blob in registration order (`MapSet::load` reads the
/// maps dir sorted by path; the JS side registers in that order), and the lobby = the last blob whose mode is LOBBY.
#[derive(Default)]
struct MapSet {
    maps: Vec<(u8, Vec<u8>)>,
    lobby: Vec<u8>,
}

thread_local! {
    static MAPS: std::cell::RefCell<MapSet> = std::cell::RefCell::new(MapSet::default());
    static ARENAS: std::cell::RefCell<Vec<Option<Box<Arena>>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `MapSet::by_id`: the lobby id → the lobby blob; else the first blob with that map id.
fn map_bytes(id: u8) -> Option<Vec<u8>> {
    MAPS.with(|m| {
        let m = m.borrow();
        if id == rush_core::deal::LOBBY {
            return (!m.lobby.is_empty()).then(|| m.lobby.clone());
        }
        m.maps.iter().find(|(x, _)| *x == id).map(|(_, b)| b.clone())
    })
}

fn map_id_of(w: &World) -> u8 {
    if w.round_index >= 1 {
        w.map_key
    } else {
        rush_core::deal::LOBBY
    }
}

fn with<R>(h: i32, f: impl FnOnce(&mut Arena) -> R) -> Option<R> {
    ARENAS.with(|a| a.borrow_mut().get_mut(h as usize).and_then(|x| x.as_mut()).map(|x| f(x)))
}

/// # Safety
/// `ptr` → `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn rs_map(ptr: *const u8, len: u32) -> i32 {
    let b = slice(ptr, len as usize).to_vec();
    let Ok(v) = MapView::new(&b) else { return -1 };
    let (id, lobby) = (v.map_id(), v.mode() as u8 == mode::LOBBY);
    MAPS.with(|m| {
        let mut m = m.borrow_mut();
        if lobby {
            m.lobby = b.clone();
        }
        m.maps.push((id, b));
    });
    0
}

/// # Safety
/// `seed_ptr` → 32 readable bytes.
#[no_mangle]
pub unsafe extern "C" fn rs_new(seed_ptr: *const u8, agent_mask: u32, final_alive: i32) -> i32 {
    let seed: [u8; 32] = match slice(seed_ptr, 32).try_into() {
        Ok(s) => s,
        Err(_) => return -1,
    };
    let Some(lb) = map_bytes(rush_core::deal::LOBBY) else { return -1 };
    let lm = match MapView::new(&lb) {
        Ok(v) => v,
        Err(_) => return -1,
    };
    let agent_mask = agent_mask as u16;
    let rate = rush_core::config_data::MOVEMENT_V4.tick_rate_hz as u32;
    let mut w = World::new(&lm, rate);
    w.reset(&lm, rate);
    let mut h = Sha;
    let ids: Vec<String> = (0..MAX_PLAYERS).map(|s| format!("bot:{s}")).collect();
    let e: Vec<rush_core::transcript::RosterEntry> = (0..MAX_PLAYERS).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
    let rh = rush_core::transcript::roster_hash(&mut h, &e);
    if final_alive < 0 {
        director::start_match(&mut w, &lm, &seed, MAX_PLAYERS as u8, &rh, &mut h);
    } else {
        director::start_final(&mut w, &lm, &seed, MAX_PLAYERS as u8, &rh, final_alive as u16, &[0; MAX_PLAYERS], &mut h);
    }
    for slot in 0..MAX_PLAYERS {
        if agent_mask >> slot & 1 == 1 {
            w.players[slot].bot.tier = rush_core::bots::tier::GOOD;
        }
    }
    intent::set_league(&mut w, agent_mask);
    let a = Box::new(Arena { w, records: [Intent::AUTO.to_bytes(); MAX_PLAYERS] });
    ARENAS.with(|v| {
        let mut v = v.borrow_mut();
        if let Some(i) = v.iter().position(|x| x.is_none()) {
            v[i] = Some(a);
            i as i32
        } else {
            v.push(Some(a));
            (v.len() - 1) as i32
        }
    })
}

#[no_mangle]
pub extern "C" fn rs_free(h: i32) {
    ARENAS.with(|v| {
        if let Some(x) = v.borrow_mut().get_mut(h as usize) {
            *x = None;
        }
    });
}

#[no_mangle]
pub extern "C" fn rs_valid(h: i32, slot: u32, code: u32, arg: i32) -> i32 {
    with(h, |a| intent::intent_valid(&a.w, slot as usize, Intent::new(code as u8, arg as i8)) as i32).unwrap_or(0)
}

fn live_mask(w: &World, agent_mask: u16) -> u16 {
    if w.round.phase != rules::phase::RUSH {
        return 0;
    }
    let mut m = 0u16;
    for s in 0..MAX_PLAYERS {
        if agent_mask >> s & 1 == 1 && w.dir.alive >> s & 1 == 1 && rules::simulates(w, s) {
            m |= 1 << s;
        }
    }
    m
}

#[no_mangle]
pub extern "C" fn rs_live(h: i32, agent_mask: u32) -> u32 {
    with(h, |a| live_mask(&a.w, agent_mask as u16) as u32).unwrap_or(0)
}

/// # Safety
/// `ptr` → 24 readable bytes.
#[no_mangle]
pub unsafe extern "C" fn rs_gate(h: i32, agent_mask: u32, ptr: *const u8) -> u32 {
    let b = slice(ptr, MAX_PLAYERS * 2);
    if b.len() != MAX_PLAYERS * 2 {
        return 0;
    }
    with(h, |a| {
        let live = live_mask(&a.w, agent_mask as u16);
        let mut cur = [Intent::AUTO.to_bytes(); MAX_PLAYERS];
        let mut auto = 0u32;
        for s in 0..MAX_PLAYERS {
            if live >> s & 1 == 0 {
                continue;
            }
            let rev = (b[s * 2] != 0xFF).then(|| Intent::from_bytes([b[s * 2], b[s * 2 + 1]]));
            match rev {
                Some(i) if intent::intent_valid(&a.w, s, i) => cur[s] = i.to_bytes(),
                _ => auto |= 1 << s,
            }
        }
        a.records = cur;
        apply_records(a);
        auto
    })
    .unwrap_or(0)
}

/// # Safety
/// `out` → 24 writable bytes.
#[no_mangle]
pub unsafe extern "C" fn rs_records(h: i32, out: *mut u8) -> i32 {
    with(h, |a| {
        let o = std::slice::from_raw_parts_mut(out, MAX_PLAYERS * 2);
        for s in 0..MAX_PLAYERS {
            o[s * 2] = a.records[s][0];
            o[s * 2 + 1] = a.records[s][1];
        }
        0
    })
    .unwrap_or(-1)
}

fn apply_records(a: &mut Arena) {
    for s in 0..MAX_PLAYERS {
        a.w.intents[s] = Intent::from_bytes(a.records[s]);
    }
}

fn tick(a: &mut Arena) {
    let mut h = Sha;
    if let Some(id) = director::needs_map(&a.w) {
        let b = map_bytes(id).expect("deal map registered");
        let v = MapView::new(&b).expect("validated");
        director::load_round(&mut a.w, &v, &mut h);
    }
    apply_records(a);
    let b = map_bytes(map_id_of(&a.w)).expect("current map registered");
    let v = MapView::new(&b).expect("validated");
    let params = MovementParams::default();
    let mut from = 0u8;
    for _ in 0..=MAX_PLAYERS + 1 {
        let mut sc = Scene::new(v);
        let mut ev = StepEvents::default();
        from = world::step_slice(&mut a.w, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ev, &mut sc, from, SLICE_BUDGET);
        if from == 0 {
            break;
        }
    }
}

#[no_mangle]
pub extern "C" fn rs_run_beat(h: i32) -> u32 {
    with(h, |a| {
        let mark = {
            let b = map_bytes(map_id_of(&a.w)).expect("current map registered");
            BeatMark::at(&a.w, &MapView::new(&b).expect("validated"))
        };
        let mut n = 0;
        while n < BEAT_TICK_CAP {
            tick(a);
            n += 1;
            let b = map_bytes(map_id_of(&a.w)).expect("current map registered");
            let v = MapView::new(&b).expect("validated");
            if intent::beat_boundary(&a.w, &v, &mark) || a.w.dir.phase >= director::phase::DONE {
                break;
            }
        }
        n
    })
    .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn rs_hash(h: i32) -> u64 {
    with(h, |a| a.w.hash()).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn rs_done(h: i32) -> i32 {
    with(h, |a| (a.w.dir.phase >= director::phase::DONE) as i32).unwrap_or(1)
}

#[no_mangle]
pub extern "C" fn rs_tick(h: i32) -> u32 {
    with(h, |a| a.w.tick).unwrap_or(0)
}

/// # Safety
/// `out` → `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn rs_view(h: i32, slot: u32, out: *mut u8, cap: u32) -> u32 {
    let s = with(h, |a| view(&a.w, (slot as usize).min(MAX_PLAYERS - 1))).unwrap_or_default();
    if s.len() > cap as usize {
        return 0;
    }
    std::ptr::copy_nonoverlapping(s.as_ptr(), out, s.len());
    s.len() as u32
}

// ------------------------------------------------------------------ facts (services/arena-gateway/src/view.rs)

fn m1(mm: i64) -> f64 {
    (mm as f64 / 100.0).round() / 10.0
}
fn s1(ticks: i64) -> f64 {
    (ticks.max(0) as f64 / 3.0).round() / 10.0
}
fn dist_m(a: rush_core::vec::IVec3, b: rush_core::vec::IVec3) -> f64 {
    let (dx, dz) = ((a.x - b.x) as f64, (a.z - b.z) as f64);
    m1((dx * dx + dz * dz).sqrt() as i64)
}
const REGIONS: [&str; 9] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW", "CENTER"];
fn region(p: rush_core::vec::IVec3, c: (i64, i64)) -> &'static str {
    let (dx, dz) = (p.x as i64 - c.0, p.z as i64 - c.1);
    if dx * dx + dz * dz < 4_000 * 4_000 {
        return "CENTER";
    }
    let mut best = (i64::MIN, 8usize);
    for (i, (ux, uz)) in intent::REGION_DIRS[..8].iter().enumerate() {
        let d = dx * *ux as i64 + dz * *uz as i64;
        if d > best.0 {
            best = (d, i);
        }
    }
    REGIONS[best.1]
}

fn mode_name(m: u8) -> &'static str {
    match m {
        mode::RACE => "race",
        mode::SURVIVAL => "survival",
        mode::SKILL => "skill",
        mode::FINAL => "final",
        _ => "none",
    }
}

fn round_no(w: &World) -> u8 {
    if w.round_index == 0 {
        0
    } else {
        match w.round.mode {
            mode::RACE => 1,
            mode::SURVIVAL => 2,
            mode::SKILL => 3,
            mode::FINAL => 4,
            _ => w.dir.round.min(4),
        }
    }
}

fn lid_states_at(w: &World, map: &MapView, tick: u32) -> Vec<u8> {
    use rush_core::hazards::defs::HazardType;
    use rush_core::hazards::lid::{LidState, MAX_LIDS_PER_GRID};
    let cfg = w.motor_config(&MovementParams::default());
    let sc = world::pose_scene(w, map, &cfg, tick);
    let hz = w.hazards(map);
    let t30 = rush_core::hazards::t30(w.t60(tick));
    let mut v = Vec::new();
    let mut st = [LidState::Idle; MAX_LIDS_PER_GRID];
    for g in 0..hz.count(HazardType::LidFlip) {
        let d = hz.lid_grid(g);
        sc.lid_states(g, &d, t30, &mut st);
        let n = (d.count() as usize).min(MAX_LIDS_PER_GRID);
        v.extend(st[..n].iter().map(|s| *s as u8));
    }
    // frames.rs packs these into nibbles (`& 0xF`) and pads to an even count; the padding lid reads as Idle (0)
    if v.len() % 2 == 1 {
        v.push(0);
    }
    v.iter().map(|x| x & 0xF).collect()
}

fn list(o: &mut String, v: impl Iterator<Item = String>) {
    o.push('[');
    for (i, x) in v.enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str(&x);
    }
    o.push(']');
}

fn facts(w: &World, map: &MapView, slot: usize, o: &mut String) {
    use rush_core::hazards::defs::HazardType;
    let me = w.players[slot].m.pos;
    // `,"next_checkpoint":{…}` (always after another field)
    let next_cp = |o: &mut String| {
        let i = w.players[slot].r.checkpoint as usize;
        if i < map.checkpoint_count() {
            let _ = write!(o, ",\"next_checkpoint\":{{\"index\":{i},\"distance_m\":{}}}", dist_m(map.checkpoint(i).center, me));
        }
    };
    match w.round.mode {
        mode::RACE => {
            let mut r = String::new();
            next_cp(&mut r);
            let _ = write!(o, "{{\"race\":{{{}}}}}", r.strip_prefix(',').unwrap_or(""));
        }
        mode::SURVIVAL => {
            let hz = w.hazards(map);
            let _ = write!(o, "{{\"survival\":{{\"floor\":{}", w.players[slot].bot.section);
            if hz.count(HazardType::GooPlane) > 0 {
                let g = hz.goo(0);
                let t60 = w.t60(w.tick);
                let t30 = rush_core::hazards::t30(t60);
                let rising = if t30 >= g.delay_ticks as i64 { g.rise_mm_per_sec as f64 / 1000.0 } else { 0.0 };
                let _ = write!(o, ",\"goo\":{{\"height_m\":{},\"rising_mps\":{}", m1(rush_core::hazards::goo_y(&g, t60) as i64), (rising * 100.0).round() / 100.0);
                let reach = rush_core::hazards::goo_ticks_to_reach(&g, me.y);
                if reach < i32::MAX as i64 {
                    let _ = write!(o, ",\"reaches_you_in_s\":{}", s1(reach - t30));
                }
                o.push('}');
            }
            next_cp(o);
            o.push_str("}}");
        }
        mode::SKILL => {
            use rush_core::hazards::{star_anchor, star_slot, STAR_GOLDEN_BASE};
            let hz = w.hazards(map);
            // the carriers list is always last, so every optional field above is written with a trailing comma
            o.push_str("{\"skill\":{");
            if w.round.rush_end > 0 {
                let _ = write!(o, "\"time_left_s\":{},", s1(w.round.rush_end as i64 - w.tick as i64));
            }
            if hz.count(HazardType::StarPickup) > 0 {
                let d = hz.star_field(0);
                let t60 = w.t60(w.tick);
                let t = rush_core::hazards::t30(t60);
                if d.wave_every_ticks > 0 && t >= 0 {
                    let e = d.wave_every_ticks as i64;
                    let _ = write!(o, "\"next_burst_in_s\":{},", s1((t / e + 1) * e - t));
                }
                let n = (d.anchor_count.max(0) as usize).min(rush_core::hazards::defs::MAX_ANCHORS);
                let c = if n > 0 { ((0..n).map(|i| d.anchors[i * 3] as i64).sum::<i64>() / n as i64, (0..n).map(|i| d.anchors[i * 3 + 2] as i64).sum::<i64>() / n as i64) } else { (0, 0) };
                let mut stars: Vec<(f64, String)> = Vec::new();
                let mut live = [0i32; 96];
                let k = rules::timed::live_stars(w, &d, w.hazard_seed, t, &mut live);
                for &id in &live[..k] {
                    if let Some(sl) = star_slot(&d, w.hazard_seed, id) {
                        let p = star_anchor(&d, &hz, sl.anchor, t60);
                        let dm = dist_m(p, me);
                        stars.push((dm, format!("{{\"class\":\"{}\",\"value\":{},\"where\":\"{}\",\"distance_m\":{dm}}}", if id >= STAR_GOLDEN_BASE { "golden" } else { "normal" }, sl.value, region(p, c))));
                    }
                }
                for ds in w.rx.drops.iter().filter(|x| !x.taken && x.tick > 0) {
                    let dm = dist_m(ds.pos, me);
                    stars.push((dm, format!("{{\"class\":\"dropped\",\"value\":1,\"where\":\"{}\",\"distance_m\":{dm}}}", region(ds.pos, c))));
                }
                stars.sort_by(|a, b| a.0.total_cmp(&b.0));
                o.push_str("\"stars\":");
                list(o, stars.into_iter().take(24).map(|x| x.1));
                o.push(',');
            }
            // carriers as slots, most stars first (view.rs sorts ties by seat id; the JS side re-sorts by id)
            let mut carriers: Vec<(i32, usize)> = (0..MAX_PLAYERS).filter(|&s| w.dir.alive >> s & 1 == 1 && w.players[s].r.score > 0).map(|s| (w.players[s].r.score, s)).collect();
            carriers.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            o.push_str("\"carriers\":");
            list(o, carriers.into_iter().map(|x| x.1.to_string()));
            o.push_str("}}");
        }
        mode::FINAL => {
            use rush_core::hazards::lid::LidState;
            let now = lid_states_at(w, map, w.tick);
            let next = lid_states_at(w, map, w.tick + intent::beat_max_ticks(w));
            let is = |v: u8, st: LidState| v == st as u8;
            let idx = |f: &dyn Fn(usize) -> bool| (0..now.len()).filter(|&i| f(i)).map(|i| i.to_string()).collect::<Vec<_>>();
            o.push_str("{\"final\":{\"lit_now\":");
            list(o, idx(&|i| is(now[i], LidState::Lit)).into_iter());
            o.push_str(",\"lighting_next_beat\":");
            list(o, idx(&|i| is(now[i], LidState::Idle) && (is(next[i], LidState::Lit) || is(next[i], LidState::Flipped))).into_iter());
            o.push_str(",\"open\":");
            list(o, idx(&|i| is(now[i], LidState::Flipped)).into_iter());
            o.push_str(",\"your_lid\":null,\"your_shelf\":null,\"sweeper_next_lids\":[],\"ring_retires_in_beats\":null}}");
        }
        _ => o.push_str("{}"),
    }
}

fn view(w: &World, slot: usize) -> String {
    let mut o = String::with_capacity(4096);
    let _ = write!(
        o,
        "{{\"tick\":{},\"round\":{},\"mode\":\"{}\",\"round_phase\":{},\"dir_phase\":{},\"done\":{},\"roster\":{},\"alive\":{},\"champion\":{},\"beat_max_ticks\":{},\"rate\":{},\"players\":",
        w.tick,
        round_no(w),
        mode_name(w.round.mode),
        w.round.phase,
        w.dir.phase,
        w.dir.phase >= director::phase::DONE,
        w.dir.roster,
        w.dir.alive,
        w.dir.champion,
        intent::beat_max_ticks(w),
        w.rate
    );
    let me = w.players[slot].m.pos;
    list(
        &mut o,
        (0..MAX_PLAYERS).map(|s| {
            let p = &w.players[s];
            let (dx, dz) = ((p.m.pos.x - me.x) as f64, (p.m.pos.z - me.z) as f64);
            format!(
                "{{\"slot\":{s},\"active\":{},\"qualified\":{},\"height_m\":{},\"distance_m\":{},\"checkpoint\":{},\"score\":{},\"falls\":{},\"hits\":{},\"elim\":{},\"metric\":{}}}",
                p.active(),
                p.r.has(sf::QUALIFIED),
                m1(p.m.pos.y as i64),
                m1((dx * dx + dz * dz).sqrt() as i64),
                p.r.checkpoint,
                p.r.score,
                p.falls,
                p.hits,
                w.dir.elim[s],
                metric(w, s)
            )
        }),
    );
    o.push_str(",\"round_facts\":");
    match map_bytes(map_id_of(w)) {
        Some(b) if w.round_index >= 1 => match MapView::new(&b) {
            Ok(map) => facts(w, &map, slot, &mut o),
            Err(_) => o.push_str("{}"),
        },
        _ => o.push_str("{}"),
    }
    o.push('}');
    o
}

/// view.rs `metric`: the per-mode standing (higher = better) behind `rank`.
fn metric(w: &World, s: usize) -> i64 {
    let p = &w.players[s];
    match w.round.mode {
        mode::RACE => p.r.checkpoint as i64 * 1_000_000 - p.r.place as i64,
        mode::SURVIVAL => p.r.height as i64,
        mode::SKILL => p.r.score as i64,
        _ => 0,
    }
}
