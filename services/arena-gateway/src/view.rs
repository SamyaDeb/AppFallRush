//! StateView builders (`schema/stateview.json` v1). Facts, not answers (AR-10): positions, timings, what happened and
//! what is legal; never a risk score or a suggested move. A rival's intent is shown only after its beat resolved
//! (AR-08). Every view is checked against the schema in the tests.

use crate::arena::{ArenaWorld, Phase, Rounds, Shared};
use crate::auth::bs58;
use crate::frames::{self, lid_list, mode_name, round_no, ROUND_NAMES};
use crate::intents;
use crate::roster::Kind;
use rush_core::bots::intent;
use rush_core::hazards::lid::LidState;
use rush_core::mapblob::mode;
use rush_core::rules::sf;
use rush_core::world::{World, MAX_PLAYERS};
use serde_json::{json, Value};
use std::time::Instant;

fn m1(mm: i64) -> f64 {
    (mm as f64 / 100.0).round() / 10.0
}

fn kind_str(k: Kind) -> &'static str {
    match k {
        Kind::Byte => "BYTE",
        Kind::House => "HOUSE",
        Kind::Bot => "BOT",
    }
}

/// A per-mode standing metric (higher = better) for `rank`.
fn metric(w: &World, s: usize) -> i64 {
    let p = &w.players[s];
    match w.round.mode {
        mode::RACE => p.r.checkpoint as i64 * 1_000_000 - p.r.place as i64,
        mode::SURVIVAL => p.r.height as i64,
        mode::SKILL => p.r.score as i64,
        _ => 0,
    }
}

/// 1-based ranks: alive first, then qualified, then the round metric, then slot.
pub fn ranks(w: &World) -> [u8; MAX_PLAYERS] {
    let mut order: Vec<usize> = (0..MAX_PLAYERS).filter(|&s| w.dir.roster >> s & 1 == 1).collect();
    order.sort_by_key(|&s| (w.dir.alive >> s & 1 == 0, !w.players[s].r.has(sf::QUALIFIED), -metric(w, s), s));
    let mut r = [0u8; MAX_PLAYERS];
    for (i, s) in order.into_iter().enumerate() {
        r[s] = i as u8 + 1;
    }
    r
}

fn rounds_survived(w: &World, s: usize) -> u8 {
    let e = w.dir.elim[s] >> 4;
    if e > 0 {
        e.saturating_sub(1)
    } else if w.dir.phase >= rush_core::rules::director::phase::DONE {
        4
    } else {
        round_no(w).saturating_sub(1)
    }
}

fn final_facts(world: &ArenaWorld, w: &World) -> Value {
    let now = lid_list(w, &world.maps, w.tick);
    let next = lid_list(w, &world.maps, w.tick + intent::beat_max_ticks(w));
    let is = |v: u8, st: LidState| v == st as u8;
    let lit_now: Vec<u16> = now.iter().filter(|(_, v)| is(*v, LidState::Lit)).map(|(i, _)| *i).collect();
    let open: Vec<u16> = now.iter().filter(|(_, v)| is(*v, LidState::Flipped)).map(|(i, _)| *i).collect();
    // a timetable fact: lids solid now that will be lit or open one Final beat from now
    let lighting: Vec<u16> = now.iter().zip(&next).filter(|((_, a), (_, b))| is(*a, LidState::Idle) && (is(*b, LidState::Lit) || is(*b, LidState::Flipped))).map(|((i, _), _)| *i).collect();
    json!({"final": {"lit_now": lit_now, "lighting_next_beat": lighting, "open": open, "your_lid": null, "your_shelf": null,
                     "sweeper_next_lids": [], "ring_retires_in_beats": null}})
}

fn s1(ticks: i64) -> f64 {
    (ticks.max(0) as f64 / 3.0).round() / 10.0
}

fn dist_m(a: rush_core::vec::IVec3, b: rush_core::vec::IVec3) -> f64 {
    let (dx, dz) = ((a.x - b.x) as f64, (a.z - b.z) as f64);
    m1((dx * dx + dz * dz).sqrt() as i64)
}

/// The compass word of a point relative to a centre (doc 05 regions; 4 m dead zone = CENTER).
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
    crate::intents::REGIONS[best.1]
}

fn map_of<'a>(world: &'a ArenaWorld, w: &World) -> Option<rush_core::mapblob::MapView<'a>> {
    rush_core::mapblob::MapView::new(world.maps.by_id(crate::sim::map_id_of(w))?).ok()
}

fn next_checkpoint(map: &rush_core::mapblob::MapView, w: &World, slot: usize) -> Option<Value> {
    let i = w.players[slot].r.checkpoint as usize;
    (i < map.checkpoint_count()).then(|| json!({"index": i, "distance_m": dist_m(map.checkpoint(i).center, w.players[slot].m.pos)}))
}

fn race_facts(world: &ArenaWorld, w: &World, slot: usize) -> Value {
    let Some(map) = map_of(world, w) else { return json!({"race": {}}) };
    let mut f = json!({});
    if let Some(c) = next_checkpoint(&map, w, slot) {
        f["next_checkpoint"] = c;
    }
    json!({"race": f})
}

fn survival_facts(world: &ArenaWorld, w: &World, slot: usize) -> Value {
    use rush_core::hazards::defs::HazardType;
    let Some(map) = map_of(world, w) else { return json!({"survival": {}}) };
    let hz = w.hazards(&map);
    let mut f = json!({"floor": w.players[slot].bot.section});
    if hz.count(HazardType::GooPlane) > 0 {
        let g = hz.goo(0);
        let t60 = w.t60(w.tick);
        let t30 = rush_core::hazards::t30(t60);
        let rising = if t30 >= g.delay_ticks as i64 { g.rise_mm_per_sec as f64 / 1000.0 } else { 0.0 };
        let mut goo = json!({"height_m": m1(rush_core::hazards::goo_y(&g, t60) as i64), "rising_mps": (rising * 100.0).round() / 100.0});
        let reach = rush_core::hazards::goo_ticks_to_reach(&g, w.players[slot].m.pos.y);
        if reach < i32::MAX as i64 {
            goo["reaches_you_in_s"] = s1(reach - t30).into();
        }
        f["goo"] = goo;
    }
    if let Some(c) = next_checkpoint(&map, w, slot) {
        f["next_checkpoint"] = c;
    }
    json!({"survival": f})
}

fn skill_facts(world: &ArenaWorld, w: &World, slot: usize) -> Value {
    use rush_core::hazards::defs::HazardType;
    use rush_core::hazards::{star_anchor, star_slot, STAR_GOLDEN_BASE};
    let Some(map) = map_of(world, w) else { return json!({"skill": {}}) };
    let hz = w.hazards(&map);
    let mut f = json!({});
    if w.round.rush_end > 0 {
        f["time_left_s"] = s1(w.round.rush_end as i64 - w.tick as i64).into();
    }
    if hz.count(HazardType::StarPickup) > 0 {
        let d = hz.star_field(0);
        let t60 = w.t60(w.tick);
        let t = rush_core::hazards::t30(t60);
        if d.wave_every_ticks > 0 && t >= 0 {
            let e = d.wave_every_ticks as i64;
            f["next_burst_in_s"] = s1((t / e + 1) * e - t).into();
        }
        let n = (d.anchor_count.max(0) as usize).min(rush_core::hazards::defs::MAX_ANCHORS);
        let c = if n > 0 { ((0..n).map(|i| d.anchors[i * 3] as i64).sum::<i64>() / n as i64, (0..n).map(|i| d.anchors[i * 3 + 2] as i64).sum::<i64>() / n as i64) } else { (0, 0) };
        let me = w.players[slot].m.pos;
        let mut stars: Vec<(f64, Value)> = Vec::new();
        let mut live = [0i32; 96];
        let k = rush_core::rules::timed::live_stars(w, &d, w.hazard_seed, t, &mut live);
        for &id in &live[..k] {
            if let Some(sl) = star_slot(&d, w.hazard_seed, id) {
                let p = star_anchor(&d, &hz, sl.anchor, t60);
                let dm = dist_m(p, me);
                stars.push((dm, json!({"class": if id >= STAR_GOLDEN_BASE { "golden" } else { "normal" }, "value": sl.value, "where": region(p, c), "distance_m": dm})));
            }
        }
        for ds in w.rx.drops.iter().filter(|x| !x.taken && x.tick > 0) {
            let dm = dist_m(ds.pos, me);
            stars.push((dm, json!({"class": "dropped", "value": 1, "where": region(ds.pos, c), "distance_m": dm})));
        }
        stars.sort_by(|a, b| a.0.total_cmp(&b.0));
        f["stars"] = stars.into_iter().take(24).map(|x| x.1).collect::<Vec<_>>().into();
    }
    let mut carriers: Vec<(i32, String)> = (0..MAX_PLAYERS).filter(|&s| w.dir.alive >> s & 1 == 1 && w.players[s].r.score > 0).map(|s| (w.players[s].r.score, world.seat_id(s))).collect();
    carriers.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    f["carriers"] = carriers.into_iter().map(|x| x.1).collect::<Vec<_>>().into();
    json!({"skill": f})
}

fn round_facts(world: &ArenaWorld, w: &World, slot: usize) -> Value {
    match w.round.mode {
        mode::FINAL => final_facts(world, w),
        mode::SKILL => skill_facts(world, w, slot),
        mode::SURVIVAL => survival_facts(world, w, slot),
        mode::RACE => race_facts(world, w, slot),
        _ => json!({}),
    }
}

fn common(world: &ArenaWorld, sh: &Shared, view: &str) -> Value {
    let w = &sh.world;
    let rn = round_no(w);
    json!({
        "view": view,
        "status": if sh.finished() { "finished" } else { "running" },
        "phase": match sh.phase { Phase::Lobby => "lobby", Phase::Decide => "decide", Phase::Resolving => "resolving", Phase::Ended => "ended" },
        "format": world.format,
        "rounds": match world.rounds { Rounds::Full => "full", Rounds::FinalOnly => "final_only" },
        "round": rn,
        "round_name": ROUND_NAMES[rn as usize],
        "mode": mode_name(w.round.mode),
        "beat": sh.beat,
        "moves": sh.moves,
        "deadline_s": sh.deadline.map(|d| (d.saturating_duration_since(Instant::now()).as_secs_f64() * 10.0).round() / 10.0),
        "onchain": {"match": bs58(&world.m.match_), "beat": sh.onchain, "last_tx": sh.last_tx},
        "events": sh.events.iter().rev().take(10).rev().collect::<Vec<_>>(),
        "error": null,
    })
}

/// The player view for `slot`. `applied_to_beat` / `error` are the last call's.
pub fn player(world: &ArenaWorld, slot: usize, applied_to_beat: Option<u32>, error: Option<String>) -> Value {
    let sh = world.shared.lock().unwrap();
    let w = &sh.world;
    let mut v = common(world, &sh, "player");
    let alive = w.dir.alive >> slot & 1 == 1;
    if !alive && sh.phase != Phase::Ended {
        v["phase"] = "spectating".into();
    }
    let seat = &world.seats[slot];
    let p = &w.players[slot];
    let rk = ranks(w);
    let applied = |s: usize| -> Option<String> {
        if world.seats[s].kind == Kind::Bot || sh.moves == 0 {
            None
        } else {
            Some(world.render(sh.last_applied[s]))
        }
    };
    let mut you = json!({"id": seat.id, "name": seat.name, "kind": kind_str(seat.kind), "slot": slot, "alive": alive,
        "qualified": p.r.has(sf::QUALIFIED), "intent": applied(slot), "height_m": m1(p.m.pos.y as i64), "falls": p.falls, "hits": p.hits});
    match w.round.mode {
        mode::RACE => you["checkpoint"] = p.r.checkpoint.into(),
        mode::SKILL => you["stars"] = p.r.score.max(0).into(),
        _ => {}
    }
    let rivals: Vec<Value> = world
        .seats
        .iter()
        .filter(|s| s.kind != Kind::Bot || w.dir.alive >> s.slot & 1 == 1)
        .map(|s| {
            let i = s.slot as usize;
            let q = &w.players[i];
            let mut r = json!({"id": s.id, "name": s.name, "kind": kind_str(s.kind), "alive": w.dir.alive >> i & 1 == 1,
                "out": w.dir.alive >> i & 1 == 0, "qualified": q.r.has(sf::QUALIFIED), "is_you": i == slot, "rank": rk[i],
                "score": if w.round.mode == mode::SKILL { q.r.score.max(0) } else { 0 }, "height_m": m1(q.m.pos.y as i64), "intent_seen": applied(i)});
            if i != slot {
                let dx = (q.m.pos.x - p.m.pos.x) as f64;
                let dz = (q.m.pos.z - p.m.pos.z) as f64;
                r["distance_m"] = m1((dx * dx + dz * dz).sqrt() as i64).into();
            }
            r
        })
        .collect();
    let legal: Vec<Value> = if alive && sh.phase != Phase::Ended { intents::legal(w).into_iter().map(|l| json!({"name": l.name, "arg_kind": l.arg_kind})).collect() } else { vec![] };
    let champ = sh.champion == Some(slot as u8);
    v["applied_to_beat"] = applied_to_beat.into();
    v["you"] = you;
    v["rivals"] = rivals.into();
    v["round_facts"] = round_facts(world, w, slot);
    // W5 R-6 (frames.md v1.1): this seat's bumps / lid events of the last resolved beat, e.g. `bumped_by: house-bolt`
    if let Some(ev) = v["events"].as_array_mut() {
        ev.extend(sh.spect.events_for(slot, sh.moves.saturating_sub(1), |s| world.seat_id(s)).into_iter().map(Value::from));
    }
    v["radio"] = sh.radio.iter().map(|(f, t)| json!({"from": f, "text": t})).collect::<Vec<_>>().into();
    v["plan"] = json!({"sealed": false, "revealed": null});
    v["legal_intents"] = legal.into();
    v["result"] = json!({"champion": champ, "rounds_survived": rounds_survived(w, slot),
        "place": if sh.phase == Phase::Ended { if champ { Some(1) } else { None } } else { None }, "crown_vault": null});
    v["error"] = error.into();
    v
}

/// Ids of the seats live in the open beat (for SSE and tests).
pub fn live_ids(world: &ArenaWorld) -> Vec<String> {
    let live = world.shared.lock().unwrap().live;
    (0..MAX_PLAYERS).filter(|s| live >> s & 1 == 1).map(|s| world.seat_id(s)).collect()
}

/// `{"t":"snapshot",…}` for a spectator connecting (or resuming).
pub fn snapshot(world: &ArenaWorld, sh: &Shared) -> Value {
    let w = &sh.world;
    let seats: Vec<Value> = world
        .seats
        .iter()
        .map(|s| json!({"slot": s.slot, "id": s.id, "name": s.name, "kind": kind_str(s.kind), "color": s.slot, "alive": w.dir.alive >> s.slot & 1 == 1, "out": w.dir.alive >> s.slot & 1 == 0}))
        .collect();
    let rn = round_no(w);
    let mut b = vec![0u8; rush_core::world::WORLD_MAX_BYTES + 512];
    let n = w.to_bytes(&mut b);
    json!({"t": "snapshot", "v": 1, "world": world.id, "match": bs58(&world.m.match_), "format": world.format,
        "rounds": match world.rounds { Rounds::Full => "full", Rounds::FinalOnly => "final_only" },
        "round": rn, "round_name": ROUND_NAMES[rn as usize], "mode": mode_name(w.round.mode), "map_key": w.map_key,
        "beat": sh.beat, "tick": w.tick, "seats": seats, "world_bytes": frames::b64(&b[..n]),
        // v1.1 (additive; `v` stays 1): the schema minor and the Champion odds as of now
        "schema": crate::spectate::SCHEMA, "odds": sh.spect.odds(|s| world.seat_id(s))})
}
