//! Spectator frame stream messages (`schema/frames.md` v1.1; the v1.1 additions are in [`crate::spectate`]). Pure functions of the World: the same preview World always
//! gives the same frames, so a replay re-derives them byte for byte.

use crate::sim::{map_id_of, MapSet, Sim, TickOut};
use base64::Engine;
use rush_core::hazards::defs::HazardType;
use rush_core::hazards::lid::{LidState, MAX_LIDS_PER_GRID};
use rush_core::mapblob::{mode, MapView};
use rush_core::rules::evt;
use rush_core::world::{ek, World, MAX_PLAYERS};
use serde_json::{json, Value};

pub fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

/// Lid states, one nibble per lid in grid order (low nibble first), grids concatenated in hazard order; `None`
/// outside Lid Flip. Computed with the program's own scene posing (Lid Frenzy drops included).
pub fn lids(w: &World, maps: &MapSet) -> Option<Vec<u8>> {
    lids_at(w, maps, w.tick)
}

/// [`lids`] at another tick of the same round (the lid schedule is a pure function of hazard time and the drop queue).
pub fn lids_at(w: &World, maps: &MapSet, tick: u32) -> Option<Vec<u8>> {
    if w.round.mode != mode::FINAL {
        return None;
    }
    let b = maps.by_id(map_id_of(w))?;
    let map = MapView::new(b).ok()?;
    let cfg = w.motor_config(&rush_core::config::MovementParams::default());
    let sc = rush_core::world::pose_scene(w, &map, &cfg, tick);
    let hz = w.hazards(&map);
    let t30 = rush_core::hazards::t30(w.t60(tick));
    let mut nibbles: Vec<u8> = Vec::new();
    let mut st = [LidState::Idle; MAX_LIDS_PER_GRID];
    for g in 0..hz.count(HazardType::LidFlip) {
        let d = hz.lid_grid(g);
        sc.lid_states(g, &d, t30, &mut st);
        let n = (d.count() as usize).min(MAX_LIDS_PER_GRID);
        nibbles.extend(st[..n].iter().map(|s| *s as u8));
    }
    let mut out = vec![0u8; nibbles.len().div_ceil(2)];
    for (i, v) in nibbles.iter().enumerate() {
        out[i / 2] |= (v & 0xF) << ((i & 1) * 4);
    }
    Some(out)
}

/// The lid states as plain values (StateView facts): (lid id, state).
pub fn lid_list(w: &World, maps: &MapSet, tick: u32) -> Vec<(u16, u8)> {
    let Some(b) = lids_at(w, maps, tick) else { return vec![] };
    let n = b.len() * 2;
    (0..n).map(|i| (i as u16, (b[i / 2] >> ((i & 1) * 4)) & 0xF)).collect()
}

/// `{"t":"frame",…}` for the World after a tick.
pub fn frame(sim: &Sim, beat: u32, pending: bool) -> Value {
    let w = &sim.w;
    let p: Vec<Value> = (0..MAX_PLAYERS)
        .filter(|&s| w.players[s].active())
        .map(|s| {
            let pl = &w.players[s];
            json!([s, pl.m.pos.x, pl.m.pos.y, pl.m.pos.z, pl.m.yaw, pl.m.flags, pl.r.flags])
        })
        .collect();
    let mut f = json!({"t": "frame", "tick": w.tick, "beat": beat, "pending": pending, "p": p});
    if let Some(l) = lids(w, sim.maps()) {
        f["lids"] = Value::from(b64(&l));
    }
    f
}

/// Spectator `event` messages for one tick's round events (`s` = the World after that tick). `round_start` (v1.1)
/// carries the real tick and the World bytes ([`crate::spectate::round_start`]).
pub fn events(s: &Sim, o: &TickOut) -> Vec<Value> {
    let mut v = Vec::new();
    for e in o.events.as_slice() {
        if e.kind != ek::ROUND {
            continue;
        }
        let kind = match e.tag {
            evt::CHECKPOINT => "checkpoint",
            evt::QUALIFIED => "qualify",
            evt::ELIMINATED => "eliminate",
            evt::OUT => "fall",
            evt::SCORED => "star",
            evt::ROUND_END => "round_end",
            evt::FINISHED => "finish",
            _ => continue,
        };
        v.push(json!({"t": "event", "tick": e.tick, "kind": kind, "a": e.slot}));
    }
    if let Some(id) = o.map_loaded {
        v.push(crate::spectate::round_start(s, id));
    }
    v
}

pub const ROUND_NAMES: [&str; 5] = ["Lobby", "Capsule Run (Race)", "Goo Tower (Survival)", "Star Fountain (Skill)", "Lid Flip (Final)"];

pub fn mode_name(m: u8) -> &'static str {
    match m {
        mode::RACE => "race",
        mode::SURVIVAL => "survival",
        mode::SKILL => "skill",
        mode::FINAL => "final",
        _ => "none",
    }
}

/// The round number shown to people (1–4; 0 before round 1).
pub fn round_no(w: &World) -> u8 {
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
