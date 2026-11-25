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
