//! Text intents (Byte / house API) ↔ rush-core `Intent` (doc 04 §5–6, doc 05 §2).
//!
//! Names come from `intent::name` / `from_name`. Arguments are words, never slot numbers: a rival id (`rivals[].id`),
//! a region, a route, a side, a shelf or a star class. `arg` missing, empty or the unrendered literal `"{{arg}}"` is
//! treated as none. Errors are readable sentences (they go into `state.error`).

use rush_core::bots::intent::{self, code, Intent};
use rush_core::world::{World, MAX_PLAYERS};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArgKind {
    None,
    Rival,
    Region,
    Route,
    Side,
    Shelf,
    Star,
}

pub const REGIONS: [&str; 9] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW", "CENTER"];
pub const ROUTES: [&str; 4] = ["fast", "safe", "left", "right"];
pub const SIDES: [&str; 2] = ["left", "right"];
pub const SHELVES: [&str; 2] = ["upper", "lower"];
pub const STARS: [&str; 3] = ["golden", "nearest", "far_side"];

pub fn arg_kind(c: u8) -> ArgKind {
    if intent::targets_rival(c) {
        return ArgKind::Rival;
    }
    match c {
        code::TAKE_ROUTE => ArgKind::Route,
        code::SPIRAL => ArgKind::Side,
        code::TAKE_SHELF => ArgKind::Shelf,
        code::HUNT_STAR => ArgKind::Star,
        code::GO_REGION => ArgKind::Region,
        _ => ArgKind::None,
    }
}

fn words(k: ArgKind) -> &'static [&'static str] {
    match k {
        ArgKind::Region => &REGIONS,
        ArgKind::Route => &ROUTES,
        ArgKind::Side => &SIDES,
        ArgKind::Shelf => &SHELVES,
        ArgKind::Star => &STARS,
        _ => &[],
    }
}

/// An entry of `legal_intents`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Legal {
    pub name: &'static str,
    pub arg_kind: ArgKind,
}

/// The intents of the current round's mode (plus `auto`), whether or not a rival target is alive right now.
pub fn legal(w: &World) -> Vec<Legal> {
    let mut v = vec![Legal { name: "auto", arg_kind: ArgKind::None }];
    for c in 1u8..40 {
        if intent::intent_mode(c) == Some(w.round.mode) && intent::name(c) != "unknown" {
            v.push(Legal { name: intent::name(c), arg_kind: arg_kind(c) });
        }
    }
    v
}

fn none_arg(a: Option<&str>) -> Option<&str> {
    match a.map(str::trim) {
        None | Some("") | Some("{{arg}}") => None,
        Some(x) => Some(x),
    }
}

/// Parses `(intent, arg)` for `slot`. `rival_slot` maps a rival id to its slot; `alive_ids` lists the valid rival ids
/// for the error message. The result is checked with `intent_valid` against `w` (the World at the beat start).
pub fn parse(w: &World, slot: usize, name: &str, arg: Option<&str>, rival_slot: impl Fn(&str) -> Option<usize>, alive_ids: &[String]) -> Result<Intent, String> {
    let name = name.trim();
    if name == "auto" {
        return Ok(Intent::AUTO);
    }
    let Some(c) = intent::from_name(name) else {
        let names: Vec<_> = legal(w).iter().map(|l| l.name).collect();
        return Err(format!("unknown intent \"{name}\"; legal now: {}", names.join(", ")));
    };
    if intent::intent_mode(c) != Some(w.round.mode) {
        let names: Vec<_> = legal(w).iter().map(|l| l.name).collect();
        return Err(format!("{name} is not legal in this round; legal now: {}", names.join(", ")));
    }
    let arg = none_arg(arg);
    let k = arg_kind(c);
    let a: i8 = match k {
        ArgKind::None => -1,
        ArgKind::Rival => {
            let Some(id) = arg else { return Err(format!("{name} needs a rival id; alive rivals: {}", alive_ids.join(", "))) };
            match rival_slot(id) {
                Some(s) if s < MAX_PLAYERS && s != slot => s as i8,
                _ => return Err(format!("{name} needs a rival id; alive rivals: {}", alive_ids.join(", "))),
            }
        }
        _ => {
            let ws = words(k);
            let Some(x) = arg else { return Err(format!("{name} needs one of: {}", ws.join(", "))) };
            match ws.iter().position(|w| w.eq_ignore_ascii_case(x)) {
                Some(i) => i as i8,
                None => return Err(format!("{name} needs one of: {}", ws.join(", "))),
            }
        }
    };
    let i = Intent::new(c, a);
    if !intent::intent_valid(w, slot, i) {
        return Err(format!("{name} is not possible now; alive rivals: {}", alive_ids.join(", ")));
    }
    Ok(i)
}

/// The text form of an applied intent (for `intent_seen`, logs): `"hunt house-bolt"`, `"go_region NE"`, `"auto"`.
pub fn render(i: Intent, slot_id: impl Fn(usize) -> String) -> String {
    if i.is_auto() {
        return "auto".into();
    }
    let n = intent::name(i.code);
    match arg_kind(i.code) {
        ArgKind::None => n.into(),
        ArgKind::Rival => format!("{n} {}", slot_id(i.arg.max(0) as usize)),
        k => words(k).get(i.arg.max(0) as usize).map_or(n.to_string(), |w| format!("{n} {w}")),
    }
}
