//! C1 differential hooks (`crates/rush-sim/c1-diff`): a bot's path probes and route choice on a posed scene, exactly
//! as [`super::bot_input`] builds its context for `slot` this tick. Diagnostics only: nothing in the game calls them.
//! The harness copies this file into the pre-C1 tree, so both engines are driven through the same code.

use super::{intent, nav, skill, tier, Ctx, BOT_PROBES};
use crate::collide::Scene;
use crate::mapblob::MapView;
use crate::world::World;

fn ctx<'a, 'm>(w: &'a World, map: &'a MapView<'m>, sc: &'a Scene<'m>, slot: usize, it: intent::Intent) -> Ctx<'a, 'm> {
    let b = w.players[slot].bot;
    Ctx {
        w,
        map,
        sc,
        cfg: w.motor_config(&crate::config::MovementParams::default()),
        slot,
        tick: w.tick,
        s: w.players[slot].m,
        sk: skill(b.tier),
        reference: b.tier == tier::REFERENCE,
        probes: core::cell::Cell::new(BOT_PROBES),
        intent: it,
    }
}

/// `hazard_at` over one path check's probes (`[x, y, z, ahead, r, ball_margin]` each), in order, on the scene's work
/// meter; `out[k]` = probe k's result. Returns (the scene's work after, probes left of [`BOT_PROBES`]).
pub fn hazard_seq(w: &World, map: &MapView, sc: &Scene, slot: usize, probes: &[[i32; 6]], out: &mut [bool]) -> (u32, u16) {
    let c = ctx(w, map, sc, slot, intent::Intent::AUTO);
    nav::diag_hazard_seq(&c, probes, out);
    (sc.work.get(), c.probes.get())
}

/// `ball_near` at `t60`.
#[allow(clippy::too_many_arguments)]
pub fn ball_near(w: &World, map: &MapView, sc: &Scene, slot: usize, x: i32, y: i32, z: i32, t60: i64, margin: i32) -> bool {
    let c = ctx(w, map, sc, slot, intent::Intent::AUTO);
    nav::diag_ball_near(&c, x, y, z, t60, margin)
}

/// `best_route(section, pref)` for `slot` with intent `it` (its arg is the rival for the follow preference).
pub fn best_route(w: &World, map: &MapView, sc: &Scene, slot: usize, it: [u8; 2], section: i32, pref: u8) -> u8 {
    let c = ctx(w, map, sc, slot, intent::Intent::from_bytes(it));
    nav::diag_best_route(&c, section, pref)
}

/// One rolling-ball lane of `ball_near` (the lane test, given the reach) on an arbitrary `BallK`.
pub fn ball_lane(bk: &crate::hazards::BallK, x: i32, y: i32, z: i32, t60: i64, reach: i64) -> bool {
    nav::diag_ball_lane(bk, x, y, z, t60, reach)
}

/// `usable` of route `i` for `slot`'s view (false = the route is left out of the route choice).
pub fn usable(w: &World, map: &MapView, sc: &Scene, slot: usize, i: usize) -> bool {
    let c = ctx(w, map, sc, slot, intent::Intent::AUTO);
    nav::diag_usable(&c, i)
}
