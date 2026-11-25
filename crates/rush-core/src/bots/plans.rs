//! Skill and Final plans: ports of `BotBrain.SkillPlan` (+ `AvoidBumpers`, `AvoidPads`), `BotBrain.FinalPlan`
//! (crumble shelves) and `LidPlan` / `PickLid` (G4.5 Lid Flip). Integers only.

use super::nav::react_to_bars;
use super::intent::{code as ic, REGION_DIRS};
use super::{before, bf, lo, steer_to, BotState, Ctx, Plan};
use crate::fx::{div_round, isqrt_i64, normalize_q15, ONE_Q15};
use crate::hazards::defs::{HazardType, StarFieldDef};
use crate::hazards::lid::{self, LidState, MAX_LIDS_PER_GRID};
use crate::hazards::{self, Hazards, STAR_DROP_BASE, STAR_GOLDEN_BASE};
use crate::input::{InputCmd, DIVE_HELD, DIVE_PRESSED, JUMP_HELD, JUMP_PRESSED};
use crate::motor::flag;
use crate::world::{MAX_DROPS, MAX_PLAYERS, MAX_RX_TILES, STAR_BITS};

fn bars(c: &Ctx, cmd: &mut InputCmd) {
    let (mut j, mut d) = (false, false);
    react_to_bars(c, cmd, &mut j, &mut d);
    if j {
        cmd.buttons |= JUMP_PRESSED | JUMP_HELD;
    }
    if d {
        cmd.buttons |= DIVE_PRESSED | DIVE_HELD;
    }
}

fn star_taken(c: &Ctx, id: i32) -> bool {
    id >= 0 && (id as usize) < STAR_BITS && (c.w.rx.star_taken[id as usize / 64] >> (id as usize % 64)) & 1 == 1
}

/// Island (platform index) a star anchor rides, or −1.
fn island_of(f: &StarFieldDef, a: i32) -> i32 {
    let at = if (a as usize) < f.attach.len() { f.attach[a as usize] } else { -1 };
    if (0..1000).contains(&at) {
        at
    } else {
        -1
    }
}

/// Star position for scoring: (x, z, value, island), or `None` when not a live, reachable target. With `islands` (Arena HUNT_STAR golden only) an island star is a target too, at its spawn-tick
/// pose, if the spring trip (≈ 3 s) fits before it expires: (x, z, value, island or −1).
fn star_target_isl(c: &Ctx, hz: &Hazards, f: &StarFieldDef, id: i32, t30: i64, islands: bool) -> Option<(i32, i32, i64, i32)> {
    if !c.sc.spend(4) {
        return None; // work budget spent
    }
    let ss = hazards::star_slot(f, hz.seed, id)?;
    if t30 < ss.spawn_t as i64 || t30 >= ss.expire_t as i64 || star_taken(c, id) {
        return None;
    }
    let isl = island_of(f, ss.anchor);
    if isl >= 0 {
        // AUTO: spring-pad island trips are not taken (see bots/mod.rs); HUNT_STAR golden takes them (`island_trip`)
        if !islands || ss.expire_t as i64 - t30 < 90 {
            return None;
        }
        let p = hazards::star_anchor(f, hz, ss.anchor, c.t60(0).max(2 * ss.spawn_t as i64));
        return Some((p.x, p.z, ss.value as i64, isl));
    }
    let t60 = c.t60(0).max(2 * ss.spawn_t as i64);
    let p = hazards::star_anchor(f, hz, ss.anchor, t60);
    let (dx, dz) = ((p.x - c.s.pos.x) as i64, (p.z - c.s.pos.z) as i64);
    // Aim where it will be when we get there (≤ 1 s lead at 5 m/s).
    let lead30 = (isqrt_i64(dx * dx + dz * dz) * 30 / 5000).min(30);
    let p = if lead30 > 0 { hazards::star_anchor(f, hz, ss.anchor, t60 + 2 * lead30) } else { p };
    Some((p.x, p.z, ss.value as i64, -1))
}

/// `SkillPlan` (simplified, see bots/mod.rs).
#[inline(never)] // keeps bot_input under the 4 KB sBPF stack frame
pub(crate) fn skill(c: &Ctx, b: &mut BotState) -> Plan {
    let hz = c.sc.hz(c.w);
    if hz.count(HazardType::StarPickup) == 0 {
        return Plan::default();
    }
    let f = hz.star_field(0);
    c.sc.spend(40); // the 1.1 KB star field decode
    let s = c.s;
    let t30 = hazards::t30(c.t60(0));
    let range = c.sk.star_pick_range_mm;
    let mut best: i32 = -1;
    let mut best_score = i64::MIN;
    let (mut bx, mut bz) = (0, 0);
    let sk = SkillIntent::of(c, &hz);
    let islands = sk.kind == sk_kind::GOLDEN;
    let mut b_island = -1i32;
    let mut consider = |id: i32, x: i32, z: i32, value: i64, island: i32, best: &mut i32, best_score: &mut i64, bx: &mut i32, bz: &mut i32| {
        let (dx, dz) = ((x - s.pos.x) as i64, (z - s.pos.z) as i64);
        let d2 = dx * dx + dz * dz;
        let dist = isqrt_i64(d2);
        if dist > range {
            return;
        }
        // an island star costs the detour via its spring (C#: + 4 m)
        let dist = if island >= 0 { dist + 4000 } else { dist };
        if !sk.auto && !sk.allows(id, x, z, dist) {
            return;
        }
        let value = if sk.auto { value } else { sk.value(id, x, z, value) };
        let mut score = value * 4_000_000 / (dist + 3000) + if id == b.target as i32 { 150 } else { 0 };
        let mut o = 0;
        while o < MAX_PLAYERS {
            if let Some(m) = c.other(o) {
                let (ox, oz) = ((x - m.pos.x) as i64, (z - m.pos.z) as i64);
                if ox * ox + oz * oz < d2 {
                    score -= if sk.auto { 250 } else { sk.crowd };
                }
            }
            o += 1;
        }
        if score > *best_score {
            *best_score = score;
            *best = id;
            *bx = x;
            *bz = z;
            b_island = island;
        }
    };
    if t30 >= 0 && f.wave_every_ticks > 0 && f.wave_size > 0 {
        let w1 = t30 / f.wave_every_ticks as i64;
        let w0 = ((t30 - f.wave_life_ticks as i64) / f.wave_every_ticks as i64).max(0).max(w1 - 16);
        let mut w = w0;
        while w <= w1 {
            let mut k = 0;
            while k < f.wave_size.min(16) {
                let id = (w * f.wave_size as i64 + k as i64) as i32;
                if id >= STAR_GOLDEN_BASE {
                    break;
                }
                if let Some((x, z, v, isl)) = star_target_isl(c, &hz, &f, id, t30, islands) {
                    consider(id, x, z, v, isl, &mut best, &mut best_score, &mut bx, &mut bz);
                }
                k += 1;
            }
            w += 1;
        }
        if f.golden_every_ticks > 0 {
            let gmax = (t30 / f.golden_every_ticks as i64).min(63);
            let mut g = 1;
            while g <= gmax {
                let id = STAR_GOLDEN_BASE + g as i32;
                if let Some((x, z, v, isl)) = star_target_isl(c, &hz, &f, id, t30, islands) {
                    consider(id, x, z, v, isl, &mut best, &mut best_score, &mut bx, &mut bz);
                }
                g += 1;
            }
        }
    }
    // Dropped stars (ring slots): grabbable after the pop; still popping ones count too (players run at them).
    let mut k = 0;
    while k < MAX_DROPS {
        let d = c.w.rx.drops[k];
        let age = c.tick as i64 - d.tick as i64;
        if d.tick != 0 && !d.taken && age >= 0 && age < c.t(f.drop_life_ticks) as i64 {
            let p = hazards::drop_pos(&f, d.pos, k as u32 + 1, f.drop_pop_ticks as i64);
            consider(STAR_DROP_BASE + k as i32, p.x, p.z, 1, -1, &mut best, &mut best_score, &mut bx, &mut bz);
        }
        k += 1;
    }
    let b_island = if best < 0 { -1 } else { b_island };
    b.target = best as i16;
    let rr = isqrt_i64(s.pos.x as i64 * s.pos.x as i64 + s.pos.z as i64 * s.pos.z as i64);
    // Arena HUNT_STAR golden: the G4.4 spring-pad island trip (`BotBrain.SteerToIsland` / `FlyTo` / `LeaveIsland`).
    let mut on_isl = false;
    let mut trip: Option<InputCmd> = None;
    if islands {
        let t60 = c.t60(0);
        on_isl = on_island(c, &hz, t60) >= 0;
        // committed to a spring flight: keep steering at that island until we land
        if s.has(flag::GROUNDED) {
            if b.wp >= FLIGHT_TAG {
                b.wp = 255;
            }
        } else if b.wp < FLIGHT_TAG && s.vel.y > 600 {
            let k = launched_toward(c, &hz);
            if k >= 0 {
                b.wp = FLIGHT_TAG + k as u8;
            }
        }
        if b.wp >= FLIGHT_TAG && b.wp != 255 && !s.has(flag::GROUNDED) {
            return Plan::of(fly_to(c, &hz, (b.wp - FLIGHT_TAG) as i32, t60));
        }
        if b_island >= 0 {
            trip = Some(steer_to_island(c, b, &hz, b_island, t60));
        } else if on_isl {
            trip = Some(leave_island(c, &hz, t60));
        }
    }
    let away = b_island >= 0 || on_isl;
    let mut cmd = if best < 0 {
        if let (false, Some((tx, tz))) = (sk.auto, sk.home) {
            steer_to(&s, tx, tz, 600) // TURNTABLE_HOLD: back to the table; HUNT_STAR golden: to the next golden's spots
        } else if rr < 1 {
            // Nothing worth it: head for the fountain ring (r 5 m on our side), where the bursts land.
            InputCmd::NEUTRAL
        } else {
            steer_to(&s, div_round(s.pos.x as i64 * 5000, rr) as i32, div_round(s.pos.z as i64 * 5000, rr) as i32, 60)
        }
    } else {
        steer_to(&s, bx, bz, 60)
    };
    if let Some(t) = trip {
        cmd = t;
    }
    // ROB (League dive steal, D-A1-3): a rival carrying stars within 5 m and not too far up or down → run at it and
    // dive within 1.5 m (the rules knock one star loose; ours to grab). Otherwise contest its star (`value`).
    let mut rob_dive = false;
    if sk.kind == sk_kind::ROB && crate::rules::league(c.w) {
        let t = c.intent.arg.max(0) as usize;
        if let Some(m) = c.other(t) {
            let (ox, oz) = ((m.pos.x - s.pos.x) as i64, (m.pos.z - s.pos.z) as i64);
            let d2 = ox * ox + oz * oz;
            if c.w.players[t].r.score > 0 && d2 < 5000 * 5000 && (m.pos.y - s.pos.y).abs() < 800 {
                cmd = steer_to(&s, m.pos.x, m.pos.z, 0);
                rob_dive = s.has(flag::GROUNDED) && s.dive_cooldown == 0 && d2 <= 1500 * 1500;
            }
        }
    }
    if rr > 16_800 && !away {
        cmd = steer_to(&s, 0, 0, 60); // stay off the rim (unless on an island trip)
    }
    avoid_bumpers(c, &hz, &mut cmd);
    if s.has(flag::GROUNDED) && b_island < 0 {
        avoid_pads(c, &hz, &mut cmd);
    }
    bars(c, &mut cmd);
    if rob_dive {
        cmd.buttons |= DIVE_PRESSED | DIVE_HELD;
    }
    let hop_every = (47 * c.cfg.rate / 30).max(1);
    if s.has(flag::GROUNDED) && c.tick % hop_every == c.slot as u32 % hop_every && rr < 14_000 && !away && !rob_dive {
        cmd.buttons |= JUMP_PRESSED | JUMP_HELD; // a hop now and then (players do)
    }
    Plan::of(cmd)
}

/// The seat's Skill (Star Fountain) intent, resolved once per tick.
struct SkillIntent {
    auto: bool,
    kind: u8,
    /// Crowd penalty per Rushling nearer the star than us (AUTO 250).
    crowd: i64,
    /// TURNTABLE_HOLD: the table centre and radius.
    home: Option<(i32, i32)>,
    home_r: i64,
    /// HUNT_STAR far side: the others' centroid.
    others: Option<(i32, i32)>,
    /// ROB: the star the rival is running for (contested), and the rival's position (its drops are worth more).
    rob_target: i32,
    rival: Option<(i32, i32)>,
}

/// HUNT_STAR golden: in the last this many 30 Hz ticks before a golden star spawns, wait at the golden anchors' centroid.
pub const GOLDEN_LEAD_T30: i64 = 90;

/// CAMP_FOUNTAIN keeps to stars within this distance of the fountain (the map centre).
pub const CAMP_RADIUS_MM: i64 = 8_000;
/// TURNTABLE_HOLD: stars off the table only within this distance of us.
pub const TABLE_REACH_MM: i64 = 4_000;

mod sk_kind {
    pub const OTHER: u8 = 0;
    pub const CAMP: u8 = 1;
    pub const GOLDEN: u8 = 2;
    pub const NEAREST: u8 = 3;
    pub const FAR: u8 = 4;
    pub const TABLE: u8 = 5;
    pub const ROB: u8 = 6;
}

impl SkillIntent {
    fn of(c: &Ctx, hz: &Hazards) -> SkillIntent {
        let mut k = SkillIntent { auto: c.intent.is_auto(), kind: sk_kind::OTHER, crowd: 250, home: None, home_r: 0, others: None, rob_target: -1, rival: None };
        if k.auto {
            return k;
        }
        match (c.intent.code, c.intent.arg) {
            (ic::CAMP_FOUNTAIN, _) => k.kind = sk_kind::CAMP,
            (ic::HUNT_STAR, 0) => {
                k.kind = sk_kind::GOLDEN;
                // shortly before the next golden spawn: its candidate spots' centroid is "home" while nothing better shows
                let f = hz.star_field(0);
                let t30 = hazards::t30(c.t60(0));
                if f.golden_every_ticks > 0 && f.golden_count > 0 && t30 >= 0 {
                    let next = (t30 / f.golden_every_ticks as i64 + 1) * f.golden_every_ticks as i64;
                    if next - t30 <= GOLDEN_LEAD_T30 {
                        let (mut x, mut z, mut n) = (0i64, 0i64, 0i64);
                        let mut g = 0;
                        while g < (f.golden_count as usize).min(crate::hazards::defs::MAX_GOLDEN) {
                            let a = f.golden[g];
                            if island_of(&f, a) < 0 {
                                let p = hazards::star_anchor(&f, hz, a, 2 * next);
                                x += p.x as i64;
                                z += p.z as i64;
                                n += 1;
                            }
                            g += 1;
                        }
                        if n > 0 {
                            k.home = Some(((x / n) as i32, (z / n) as i32));
                        }
                    }
                }
            }
            (ic::ROB, t) if t >= 0 && (t as usize) < MAX_PLAYERS => {
                k.kind = sk_kind::ROB;
                let t = t as usize;
                if let Some(m) = c.other(t) {
                    k.rival = Some((m.pos.x, m.pos.z));
                    if c.w.players[t].is_bot() {
                        k.rob_target = c.w.players[t].bot.target as i32;
                    }
                }
            }
            (ic::HUNT_STAR, 1) => {
                k.kind = sk_kind::NEAREST;
                k.crowd = 0;
            }
            (ic::HUNT_STAR, _) => {
                k.kind = sk_kind::FAR;
                k.crowd = 600;
                let (mut x, mut z, mut n) = (0i64, 0i64, 0i64);
                let mut o = 0;
                while o < MAX_PLAYERS {
                    if let Some(m) = c.other(o) {
                        x += m.pos.x as i64;
                        z += m.pos.z as i64;
                        n += 1;
                    }
                    o += 1;
                }
                if n > 0 {
                    k.others = Some(((x / n) as i32, (z / n) as i32));
                }
            }
            (ic::TURNTABLE_HOLD, _) if hz.count(HazardType::TurnTable) > 0 => {
                k.kind = sk_kind::TABLE;
                let t = hz.turn_table(0);
                k.home = Some((t.center_x, t.center_z));
                k.home_r = t.radius as i64;
            }
            _ => {}
        }
        k
    }

    /// Is star `id` at (x, z), `dist` from us, a candidate under this intent?
    fn allows(&self, id: i32, x: i32, z: i32, dist: i64) -> bool {
        match self.kind {
            // HUNT_STAR golden, in the lead window before a golden spawn: only goldens (else wait at their spots)
            sk_kind::GOLDEN => self.home.is_none() || (STAR_GOLDEN_BASE..STAR_DROP_BASE).contains(&id),
            sk_kind::CAMP => dist2d(x, z, 0, 0) <= CAMP_RADIUS_MM,
            sk_kind::TABLE => match self.home {
                Some((hx, hz)) => dist2d(x, z, hx, hz) <= self.home_r || dist <= TABLE_REACH_MM,
                None => true,
            },
            _ => true,
        }
    }

    /// Star value under this intent: golden ×3 (HUNT_STAR golden), 1 for every star (nearest), + 1 per 6 m from the
    /// others' centroid (far side).
    fn value(&self, id: i32, x: i32, z: i32, v: i64) -> i64 {
        match self.kind {
            sk_kind::GOLDEN if (STAR_GOLDEN_BASE..STAR_DROP_BASE).contains(&id) => v * 3,
            sk_kind::NEAREST => 1,
            sk_kind::FAR => match self.others {
                Some((ox, oz)) => v + dist2d(x, z, ox, oz) / 6000,
                None => v,
            },
            // ROB: the rival's own target ×3; a dropped star near the rival (≤ 4 m: likely its own) ×2
            sk_kind::ROB if id >= 0 && id == self.rob_target => v * 3,
            sk_kind::ROB if id >= STAR_DROP_BASE => match self.rival {
                Some((rx, rz)) if dist2d(x, z, rx, rz) <= 4000 => v * 2,
                _ => v,
            },
            _ => v,
        }
    }
}

// ------------------------------------------------------------------ Arena: spring-pad island trips (HUNT_STAR golden)

/// `BotState::wp` during Skill: `FLIGHT_TAG + island` while committed to a spring flight (255 / anything lower =
/// none). Skill never uses `wp` otherwise; the Final's lid plan reads it only as "noticed lid" (< 81), so a tagged
/// value left over reads as none there too.
pub const FLIGHT_TAG: u8 = 200;

/// The island (platform) we stand on at hazard time `t60`, or −1 (`BotBrain.OnIsland`).
fn on_island(c: &Ctx, hz: &Hazards, t60: i64) -> i32 {
    let s = &c.s;
    if s.pos.y < 500 {
        return -1;
    }
    let n = hz.count(HazardType::MovingPlatform).min(16);
    let mut i = 0;
    while i < n {
        let p = hz.platform(i);
        let ctr = hazards::platform_center(&p, t60);
        if (s.pos.x - ctr.x).abs() <= p.half_x + 100 && (s.pos.z - ctr.z).abs() <= p.half_z + 100 && s.pos.y >= ctr.y && s.pos.y <= ctr.y + p.half_y + 1500 {
            return i as i32;
        }
        i += 1;
    }
    -1
}

/// The spring pad whose launch points at `island`'s middle position (cos > 0.8), or −1 (`BotBrain.PadFor`).
fn pad_for(hz: &Hazards, island: i32) -> i32 {
    let np = hz.count(HazardType::MovingPlatform);
    if island < 0 || island as usize >= np {
        return -1;
    }
    let pl = hz.platform(island as usize);
    let n = hz.count(HazardType::SpringPad).min(16);
    let (mut best, mut best_c) = (-1i32, 800i64); // cos × 1000
    let mut i = 0;
    while i < n {
        let p = hz.pad(i);
        let (lx, lz) = (p.launch_x_cms as i64, p.launch_z_cms as i64);
        let (tx, tz) = ((pl.center_x - p.center_x) as i64, (pl.center_z - p.center_z) as i64);
        let ll = isqrt_i64(lx * lx + lz * lz) * isqrt_i64(tx * tx + tz * tz);
        if ll >= 1 {
            let cs = (lx * tx + lz * tz) * 1000 / ll;
            if cs > best_c {
                best_c = cs;
                best = i as i32;
            }
        }
        i += 1;
    }
    best
}

/// Just thrown by a spring pad (rising, within 2.5 m of one): the island it launches toward, or −1.
fn launched_toward(c: &Ctx, hz: &Hazards) -> i32 {
    let n = hz.count(HazardType::SpringPad).min(16);
    let np = hz.count(HazardType::MovingPlatform).min(16);
    let mut i = 0;
    while i < n {
        let p = hz.pad(i);
        let (dx, dz) = ((c.s.pos.x - p.center_x) as i64, (c.s.pos.z - p.center_z) as i64);
        if dx * dx + dz * dz <= 2500 * 2500 {
            let mut k = 0;
            while k < np {
                if pad_for(hz, k as i32) == i as i32 {
                    return k as i32;
                }
                k += 1;
            }
        }
        i += 1;
    }
    -1
}

/// Spring flight from a pad top to an island top `dy` mm higher: (30 Hz ticks, horizontal mm) (`BotBrain.Flight`).
fn flight(c: &Ctx, p: &crate::hazards::defs::SpringPadDef, dy: i64) -> (i64, i64) {
    let vy = p.launch_y_cms as i64 * 10; // mm/s
    let vh = isqrt_i64(p.launch_x_cms as i64 * p.launch_x_cms as i64 + p.launch_z_cms as i64 * p.launch_z_cms as i64) * 10;
    let g = (c.cfg.gravity as i64).max(1000); // mm/s² (C#: max 1 m/s²)
    let gf = (g * (c.cfg.fall_multiplier_permille as i64).max(1000) / 1000).max(1);
    let up_ms = vy * 1000 / g;
    let apex = vy * vy / (2 * g);
    let fall = (apex - dy).max(50);
    let down_ms = isqrt_i64(2 * fall * 1_000_000 / gf);
    let ms = up_ms + down_ms;
    ((ms * 30 + 500) / 1000, vh * ms / 1000)
}

/// In the air toward an island: steer at it only within 30° of the flight direction, else keep the flight line.
fn fly_to(c: &Ctx, hz: &Hazards, island: i32, t60: i64) -> InputCmd {
    let s = &c.s;
    if island < 0 || island as usize >= hz.count(HazardType::MovingPlatform) {
        return InputCmd::NEUTRAL;
    }
    let ctr = hazards::platform_center(&hz.platform(island as usize), t60 + 16);
    let (vx, vz) = (s.vel.x as i64, s.vel.z as i64);
    let (tx, tz) = ((ctr.x - s.pos.x) as i64, (ctr.z - s.pos.z) as i64);
    let (vl, tl) = (isqrt_i64(vx * vx + vz * vz), isqrt_i64(tx * tx + tz * tz));
    if vl < 50 || tl < 1 || (vx * tx + vz * tz) * 1000 >= 866 * vl * tl {
        return steer_to(s, ctr.x, ctr.z, 30);
    }
    steer_to(s, s.pos.x + div_round(vx * 3000, vl) as i32, s.pos.z + div_round(vz * 3000, vl) as i32, 30)
}

/// Back from an island: run in 30° off the island's line (missing its spring) and hop at its inner edge.
fn leave_island(c: &Ctx, hz: &Hazards, t60: i64) -> InputCmd {
    let s = &c.s;
    let rr = isqrt_i64(s.pos.x as i64 * s.pos.x as i64 + s.pos.z as i64 * s.pos.z as i64);
    let (ux, uz) = if rr < 1 { (0, 0) } else { (s.pos.x as i64 * 1000 / rr, s.pos.z as i64 * 1000 / rr) };
    let sn: i64 = if c.slot & 1 == 0 { 497 } else { -497 }; // sin / cos of ±0.52 rad, × 1000
    let cs: i64 = 868;
    let tx = (ux * cs - uz * sn) * 10_000 / 1_000_000;
    let tz = (ux * sn + uz * cs) * 10_000 / 1_000_000;
    let mut cmd = steer_to(s, tx as i32, tz as i32, 30);
    let i = on_island(c, hz, t60);
    if i < 0 || !s.has(flag::GROUNDED) || rr < 1 {
        return cmd;
    }
    let p = hz.platform(i as usize);
    let ctr = hazards::platform_center(&p, t60);
    // 0.45 m further in: off the island → jump now
    let ax = s.pos.x as i64 - s.pos.x as i64 * 450 / rr;
    let az = s.pos.z as i64 - s.pos.z as i64 * 450 / rr;
    if (ax - ctr.x as i64).abs() > p.half_x as i64 || (az - ctr.z as i64).abs() > p.half_z as i64 {
        cmd.buttons |= JUMP_PRESSED | JUMP_HELD;
    }
    cmd
}

/// To an island by its spring: wait 2.5 m short of the pad until the island will be under the landing point, then
/// run over the pad (the launch does the rest); in the air steer at the island (`BotBrain.SteerToIsland`).
fn steer_to_island(c: &Ctx, b: &mut BotState, hz: &Hazards, island: i32, t60: i64) -> InputCmd {
    let s = &c.s;
    let pl = hz.platform(island as usize);
    if on_island(c, hz, t60) == island {
        let ctr = hazards::platform_center(&pl, t60 + 6);
        return steer_to(s, ctr.x, ctr.z, 60);
    }
    let pi = pad_for(hz, island);
    if pi < 0 {
        let ctr = hazards::platform_center(&pl, t60);
        return steer_to(s, ctr.x, ctr.z, 60);
    }
    let p = hz.pad(pi as usize);
    let (lx, lz) = (p.launch_x_cms as i64, p.launch_z_cms as i64);
    let dl = isqrt_i64(lx * lx + lz * lz).max(1);
    let (dlx, dlz) = (lx * 1000 / dl, lz * 1000 / dl); // unit × 1000
    let (rx, rz) = ((s.pos.x - p.center_x) as i64, (s.pos.z - p.center_z) as i64);
    let along = (rx * dlx + rz * dlz) / 1000; // < 0: short of the pad
    if !s.has(flag::GROUNDED) && (along > -400 || s.vel.y > 300) {
        if s.vel.y > 600 && along > -1200 {
            b.wp = FLIGHT_TAG + island as u8; // launched by the pad
        }
        return fly_to(c, hz, island, t60);
    }
    let (fly30, reach) = flight(c, &p, (pl.center_y + pl.half_y - p.center_y) as i64);
    let (wx, wz) = (p.center_x as i64 - dlx * 2500 / 1000, p.center_z as i64 - dlz * 2500 / 1000);
    let lateral = ((rx * dlz - rz * dlx) / 1000).abs();
    let committed = along > -2700 && lateral < 700;
    let to_pad30 = (-along).max(0) * 30 / 5000 + 2;
    let from = -(p.half_x.max(p.half_z) as i64) * 7 / 10;
    let (lpx, lpz) = (p.center_x as i64 + dlx * (from + reach) / 1000, p.center_z as i64 + dlz * (from + reach) / 1000);
    let ctr = hazards::platform_center(&pl, t60 + 2 * (to_pad30 + fly30));
    let margin = if committed { 200 } else { 450 };
    let good = (lpx - ctr.x as i64).abs() <= (pl.half_x - margin) as i64 && (lpz - ctr.z as i64).abs() <= (pl.half_z - margin) as i64;
    let over = (p.center_x as i64 + dlx * 3, p.center_z as i64 + dlz * 3); // 3 m past the pad centre
    if committed {
        return if good { steer_to(s, over.0 as i32, over.1 as i32, 30) } else { steer_to(s, wx as i32, wz as i32, 30) };
    }
    let (ddx, ddz) = (wx - s.pos.x as i64, wz - s.pos.z as i64);
    if ddx * ddx + ddz * ddz > 500 * 500 {
        return steer_to(s, wx as i32, wz as i32, 30);
    }
    if good {
        return steer_to(s, over.0 as i32, over.1 as i32, 30);
    }
    // hold at the wait point, facing the launch
    let mut hold = InputCmd::NEUTRAL;
    hold.cam_yaw = (crate::fx::atan2_yaw256(dlx as i32, dlz as i32, s.yaw) as u16) << 8;
    hold
}

/// Re-normalise an accumulated stick (ax, az) to length 127, keeping the camera yaw.
fn set_stick(cmd: &mut InputCmd, ax: i64, az: i64) {
    let l = isqrt_i64(ax * ax + az * az);
    if l < 1 {
        return;
    }
    cmd.move_x = div_round(ax * 127, l) as i8;
    cmd.move_y = div_round(az * 127, l) as i8;
}

/// `AvoidBumpers`: detour round a bumper whose disc (+1.2 m) is on the way ahead; push away within 2.2 m.
fn avoid_bumpers(c: &Ctx, hz: &Hazards, cmd: &mut InputCmd) {
    let (mut ax, mut az) = (cmd.move_x as i64 * 16, cmd.move_y as i64 * 16);
    let ml = isqrt_i64(ax * ax + az * az);
    let n = hz.count(HazardType::Bumper);
    let s = &c.s;
    let mut i = 0;
    while i < n {
        let d = hz.bumper(i);
        let (bx, bz) = ((d.center_x - s.pos.x) as i64, (d.center_z - s.pos.z) as i64);
        let dist = isqrt_i64(bx * bx + bz * bz);
        let r = d.radius as i64;
        if ml > 16 && dist < 6000 {
            let u = normalize_q15(ax, 0, az);
            let (ux, uz) = (u[0] as i64, u[2] as i64);
            let along = div_round(bx * ux + bz * uz, ONE_Q15 as i64);
            let side = div_round(bx * uz - bz * ux, ONE_Q15 as i64);
            let rr = r + 1200;
            if along > 0 && side.abs() < rr {
                let push = (rr - side.abs()) * 160 * 16 / rr * if side >= 0 { -1 } else { 1 };
                ax += div_round(uz * push, ONE_Q15 as i64);
                az += div_round(-ux * push, ONE_Q15 as i64);
            }
        }
        let reach = r + 2200;
        if dist < reach && dist > 1 {
            let w = (reach - dist) * 260 * 16 / reach;
            ax -= div_round(bx * w, dist);
            az -= div_round(bz * w, dist);
        }
        i += 1;
    }
    set_stick(cmd, ax, az);
}

/// `AvoidPads`: detour round a spring pad (+0.9 m) on the way ahead.
fn avoid_pads(c: &Ctx, hz: &Hazards, cmd: &mut InputCmd) {
    let (mut ax, mut az) = (cmd.move_x as i64 * 16, cmd.move_y as i64 * 16);
    if ax == 0 && az == 0 {
        return;
    }
    let u = normalize_q15(ax, 0, az);
    let (ux, uz) = (u[0] as i64, u[2] as i64);
    let n = hz.count(HazardType::SpringPad);
    let s = &c.s;
    let mut i = 0;
    while i < n {
        let p = hz.pad(i);
        let (bx, bz) = ((p.center_x - s.pos.x) as i64, (p.center_z - s.pos.z) as i64);
        let dist = isqrt_i64(bx * bx + bz * bz);
        let r = p.half_x.max(p.half_z) as i64 * 14 / 10 + 900;
        if dist <= 5000 && dist > 1 {
            let along = div_round(bx * ux + bz * uz, ONE_Q15 as i64);
            let side = div_round(bx * uz - bz * ux, ONE_Q15 as i64);
            if along > -300 && side.abs() < r {
                let push = (r - side.abs()) * 200 * 16 / r * if side >= 0 { -1 } else { 1 };
                ax += div_round(uz * push, ONE_Q15 as i64);
                az += div_round(-ux * push, ONE_Q15 as i64);
            }
        }
        i += 1;
    }
    set_stick(cmd, ax, az);
}

/// `FinalPlan`: Lid Flip grids, else crumble shelves.
#[inline(never)] // keeps bot_input under the 4 KB sBPF stack frame
pub(crate) fn final_plan(c: &Ctx, b: &mut BotState) -> Plan {
    let hz = c.sc.hz(c.w);
    if hz.count(HazardType::LidFlip) > 0 {
        return Plan::of(lid_plan(c, b, &hz));
    }
    if hz.count(HazardType::CrumbleTile) > 0 {
        return Plan::of(crumble_plan(c, b, &hz));
    }
    Plan::default()
}

// ------------------------------------------------------------------ crumble shelves

fn touched(c: &Ctx, d: &crate::hazards::defs::TileGridDef, i: usize) -> bool {
    if i >= MAX_RX_TILES {
        return false;
    }
    let ct = c.w.rx.tile_contact[i];
    if ct == 0 || c.tick < ct {
        return false;
    }
    let back = d.respawn_for(i as i32) as u32;
    !(back != 0 && c.tick >= ct + d.wobble_ticks as u32 + back)
}

fn tile_center(d: &crate::hazards::defs::TileGridDef, id: i32) -> (i32, i32) {
    let k = id % d.per_shelf().max(1);
    (d.origin_x + (k % d.cols) * d.tile + d.tile / 2, d.origin_z + (k / d.cols) * d.tile + d.tile / 2)
}

fn crumble_plan(c: &Ctx, b: &mut BotState, hz: &Hazards) -> InputCmd {
    let g = hz.tile_grid(0);
    let s = c.s;
    let shelves = g.shelf_count.max(1);
    let mut shelf = shelves - 1;
    let mut i = 0;
    while i < shelves {
        if s.pos.y >= g.shelf_tops[i as usize] - 300 {
            shelf = i;
            break;
        }
        i += 1;
    }
    let per = g.per_shelf().max(1);
    let (lo_id, hi_id) = (shelf * per, ((shelf + 1) * per).min(MAX_RX_TILES as i32));
    let mut intact = 0;
    let mut i = lo_id;
    while i < hi_id {
        if !touched(c, &g, i as usize) {
            intact += 1;
        }
        i += 1;
    }
    let need_new = b.target < 0 || b.target as i32 / per != shelf || touched(c, &g, b.target as usize) || {
        let (cx, cz) = tile_center(&g, b.target as i32);
        let (dx, dz) = ((cx - s.pos.x) as i64, (cz - s.pos.z) as i64);
        dx * dx + dz * dz < 500 * 500
    };
    if need_new {
        let drop_down = intact < 6 && shelf < shelves - 1;
        let mut best = -1i32;
        let mut best_score = i64::MAX;
        let mut i = lo_id;
        while i < hi_id {
            let t = touched(c, &g, i as usize);
            if drop_down != t {
                i += 1;
                continue;
            }
            let (x, z) = tile_center(&g, i);
            let (dx, dz) = ((x - s.pos.x) as i64, (z - s.pos.z) as i64);
            let mut d = isqrt_i64(dx * dx + dz * dz);
            if d < 400 && !drop_down {
                d += 2500;
            } else if !drop_down && d > 2400 {
                d += (d - 2400) * 2;
            }
            let mut crowd = 0i64;
            let mut o = 0;
            while o < MAX_PLAYERS {
                if let Some(m) = c.other(o) {
                    let (ox, oz) = ((x - m.pos.x) as i64, (z - m.pos.z) as i64);
                    if ox.abs() < 3000 && oz.abs() < 3000 {
                        let od = isqrt_i64(ox * ox + oz * oz);
                        if od < 3000 {
                            crowd += (3000 - od) * 8 / 10;
                        }
                    }
                }
                o += 1;
            }
            let score = d + crowd + (b.rand() % 600) as i64;
            if score < best_score {
                best_score = score;
                best = i;
            }
            i += 1;
        }
        b.target = best as i16;
    }
    if b.target < 0 {
        return InputCmd::NEUTRAL;
    }
    let (tx, tz) = tile_center(&g, b.target as i32);
    let mut cmd = steer_to(&s, tx, tz, 60);
    bars(c, &mut cmd);
    cmd
}

// ------------------------------------------------------------------ lid flip (G4.5)

#[inline]
fn lid_safe(st: LidState) -> bool {
    st == LidState::Idle
}

/// The highest lid grid whose top is at or below the feet + 0.3 m, or −1.
fn lid_grid_under(c: &Ctx, hz: &Hazards) -> i32 {
    let n = hz.count(HazardType::LidFlip).min(4);
    let mut best = -1i32;
    let mut best_top = i32::MIN;
    let mut g = 0;
    while g < n {
        let d = hz.lid_grid(g);
        if c.s.pos.y >= d.top - 300 && d.top > best_top {
            best = g as i32;
            best_top = d.top;
        }
        g += 1;
    }
    best
}

/// `LidPlan`. State reuse (Final only): `section` = grid, `wp` = noticed lid (255 none), `aux_tick` = re-score tick,
/// `progress_tick` = ignore-until (with `bf::LID_IGNORE`).
fn lid_plan(c: &Ctx, b: &mut BotState, hz: &Hazards) -> InputCmd {
    let gi = lid_grid_under(c, hz);
    if gi < 0 {
        return InputCmd::NEUTRAL;
    }
    let d = hz.lid_grid(gi as usize);
    let count = (d.count() as usize).min(MAX_LIDS_PER_GRID);
    let s = c.s;
    let t30 = hazards::t30(c.t60(0));
    let mut seen = [LidState::Idle; MAX_LIDS_PER_GRID];
    c.sc.lid_states(gi as usize, &d, (t30 - c.sk.lid_lag as i64).max(0), &mut seen);
    let grounded = s.has(flag::GROUNDED);
    let under = if grounded { d.lid_under(s.pos.x, s.pos.y, s.pos.z) } else { -1 };
    let under_lit = under >= 0 && !lid_safe(seen[under as usize]);
    if under_lit && under != b.wp as i32 {
        b.wp = under as u8;
        b.set(bf::LID_IGNORE, false);
        // A bad moment: the lid lighting under us is noticed 14–26 ticks (30 Hz) late; more once only the 3 × 3s are left.
        let g0 = hz.lid_grid(0);
        let late = g0.ring_retire_count > 0 && t30 >= g0.ring_retire_ticks[(g0.ring_retire_count - 1) as usize] as i64;
        let pct = c.sk.lid_misjudge_pct + if late && !c.reference { 20 } else { 0 };
        if b.rand() % 100 < pct {
            b.set(bf::LID_IGNORE, true);
            b.progress_tick = lo(c.tick + c.t(14 + (b.rand() % 13) as i32) as u32);
        }
    } else if !under_lit {
        b.wp = 255;
    }
    if under_lit && b.has(bf::LID_IGNORE) && before(c.tick, b.progress_tick) {
        let mut stay = InputCmd::NEUTRAL;
        bars(c, &mut stay);
        return stay;
    }
    let panic = under_lit && b.has(bf::LID_IGNORE);
    if panic {
        b.set(bf::LID_IGNORE, false);
    }
    let ss = hz.sweeper_start();
    let sweeping = hz.count(HazardType::SpinnerBar) > 0 && (ss == i32::MIN || t30 + 30 >= ss as i64);
    let target_bad = b.target < 0 || b.section as i32 != gi || b.target as usize >= count || !lid_safe(seen[b.target as usize]);
    if target_bad || under_lit || !before(c.tick, b.aux_tick) {
        let prev = if b.section as i32 == gi { b.target as i32 } else { -1 };
        b.target = pick_lid(c, b, &d, &seen, prev, sweeping, under) as i16;
        b.section = gi as u8;
        b.aux_tick = lo(c.tick + c.t(9) as u32);
    }
    if b.target < 0 {
        let mut hold = steer_to(&s, d.origin_x, d.origin_z, 60);
        if grounded && under >= 0 && lid_safe(seen[under as usize]) {
            hold.move_x = 0;
            hold.move_y = 0;
        }
        bars(c, &mut hold);
        return hold;
    }
    let (mut tx, _, mut tz) = d.lid_center(b.target as i32);
    // Arena TAKE_SHELF lower: on an upper grid, walk into the nearest open lid to drop to the shelf below.
    if c.intent.code == ic::TAKE_SHELF && c.intent.arg == 1 && grounded && has_grid_below(hz, gi as usize) {
        if let Some((ox, oz)) = nearest_open_lid(c, &d, &seen) {
            tx = ox;
            tz = oz;
        }
    }
    let mut cmd = steer_to(&s, tx, tz, 60);
    let (dx, dz) = ((tx - s.pos.x) as i64, (tz - s.pos.z) as i64);
    let dist = isqrt_i64(dx * dx + dz * dz);
    if panic && grounded {
        if b.rand() % 2 == 0 {
            cmd.move_x = 0;
            cmd.move_y = 0;
        }
        cmd.buttons |= JUMP_PRESSED | JUMP_HELD;
    } else if let Some(hit) = hunt_dive(c, &d, &seen) {
        // Arena HUNT / BAIT: the quarry is within reach on a lit / warned lid (or next to one): dive into it.
        cmd = hit;
    } else if dist < 220 && grounded {
        cmd.move_x = 0;
        cmd.move_y = 0;
    } else if grounded && dist > 900 {
        // Hop an open lid between us and the target: look 0.8 m ahead.
        let ax = s.pos.x + div_round(dx * 800, dist) as i32;
        let az = s.pos.z + div_round(dz * 800, dist) as i32;
        let ahead = d.lid_under(ax, d.top, az);
        if ahead >= 0 && ahead != under && !lid::lid_solid(seen[ahead as usize]) {
            cmd.buttons |= JUMP_PRESSED | JUMP_HELD;
        }
    }
    bars(c, &mut cmd);
    cmd
}

/// `PickLid`: score the safe-looking lids (distance, ring, crowd, sweeper hub, stay bonus), then re-score the best
/// five with the way there (open / yellow lids crossed every 0.6 m).
fn pick_lid(c: &Ctx, b: &mut BotState, d: &crate::hazards::defs::LidGridDef, seen: &[LidState; MAX_LIDS_PER_GRID], current: i32, sweeping: bool, under: i32) -> i32 {
    let s = c.s;
    let count = (d.count() as usize).min(MAX_LIDS_PER_GRID);
    let mut top = [(-1i32, i64::MAX); 5];
    let mut i = 0;
    while i < count {
        if !lid_safe(seen[i]) {
            i += 1;
            continue;
        }
        if !c.sc.spend(2) {
            break; // work budget spent: score what was seen so far
        }
        let (x, _, z) = d.lid_center(i as i32);
        let (dx, dz) = ((x - s.pos.x) as i64, (z - s.pos.z) as i64);
        let ring = d.ring(i as i32) as i64;
        let mut score = isqrt_i64(dx * dx + dz * dz) + ring * 650;
        if ring >= 2 && ring == d.mid() as i64 {
            score += 900;
        }
        let ii = i as i32;
        if sweeping && ring == 0 {
            score += 2600;
        } else if sweeping && ring == 1 && (ii % d.n == d.mid() || ii / d.n == d.mid()) {
            score += 700;
        }
        if ii == current {
            score -= 700;
        }
        if ii == under {
            score -= 400;
        }
        let mut o = 0;
        let quarry = rival_slot(c);
        while o < MAX_PLAYERS {
            if Some(o) == quarry {
                o += 1;
                continue; // Arena HUNT / BAIT: the quarry's lid is where we want to be, not a crowd to avoid
            }
            if let Some(m) = c.other(o) {
                if (m.pos.y - d.top).abs() <= 1500 {
                    let (ox, oz) = ((x - m.pos.x) as i64, (z - m.pos.z) as i64);
                    // cheap exact reject before the square root (od < 2200 needs |ox|, |oz| < 2200)
                    if ox.abs() < 2200 && oz.abs() < 2200 {
                        let od = isqrt_i64(ox * ox + oz * oz);
                        if od < 2200 {
                            score += (2200 - od) * 11 / 10;
                        }
                    }
                }
            }
            o += 1;
        }
        if !c.intent.is_auto() {
            score += intent_lid_bias(c, d, seen, ii, x, z, current, under);
        }
        if !c.reference {
            score += (b.rand() % 500) as i64;
        }
        let mut j = 0;
        while j < 5 {
            if score < top[j].1 {
                let mut m = 4;
                while m > j {
                    top[m] = top[m - 1];
                    m -= 1;
                }
                top[j] = (ii, score);
                break;
            }
            j += 1;
        }
        i += 1;
    }
    let mut best = -1;
    let mut best_score = i64::MAX;
    for (id, base) in top {
        if id < 0 {
            continue;
        }
        let (x, _, z) = d.lid_center(id);
        let (dx, dz) = ((x - s.pos.x) as i64, (z - s.pos.z) as i64);
        let dist = isqrt_i64(dx * dx + dz * dz);
        let mut score = base;
        let steps = (dist / 600).min(40);
        let mut last = under;
        let mut q = 1;
        while q < steps {
            let px = s.pos.x + (dx * q / steps) as i32;
            let pz = s.pos.z + (dz * q / steps) as i32;
            let l = d.lid_under(px, d.top, pz);
            if l != last && l != id {
                last = l;
                if l < 0 {
                    score += 6000;
                } else {
                    let st = seen[l as usize];
                    if st == LidState::Lit {
                        score += 1800;
                    } else if !lid::lid_solid(st) {
                        score += 1200;
                    } else if st == LidState::RetireWarn {
                        score += 600;
                    }
                }
            }
            q += 1;
        }
        if score < best_score {
            best_score = score;
            best = id;
        }
    }
    best
}

// ------------------------------------------------------------------ Arena intents (Lid Flip)

/// The rival slot a HUNT / BAIT intent points at, if it is visible.
fn rival_slot(c: &Ctx) -> Option<usize> {
    if (c.intent.code == ic::HUNT || c.intent.code == ic::BAIT) && c.intent.arg >= 0 {
        let t = c.intent.arg as usize;
        if c.other(t).is_some() {
            return Some(t);
        }
    }
    None
}

#[inline]
fn dist2d(ax: i32, az: i32, bx: i32, bz: i32) -> i64 {
    let (dx, dz) = ((ax - bx) as i64, (az - bz) as i64);
    isqrt_i64(dx * dx + dz * dz)
}

/// Any of lid `i`'s 4 neighbours lit, warned or open (a trap next to it).
fn trap_next_to(d: &crate::hazards::defs::LidGridDef, seen: &[LidState; MAX_LIDS_PER_GRID], i: i32) -> bool {
    let (r, col) = (i / d.n, i % d.n);
    let nb = [(r - 1, col), (r + 1, col), (r, col - 1), (r, col + 1)];
    let mut k = 0;
    while k < 4 {
        let (rr, cc) = nb[k];
        if rr >= 0 && cc >= 0 && rr < d.n && cc < d.n {
            let j = (rr * d.n + cc) as usize;
            if j < MAX_LIDS_PER_GRID && seen[j] != LidState::Idle {
                return true;
            }
        }
        k += 1;
    }
    false
}

/// Extra lid score (lower = better) from the seat's Arena intent. Bounded, integer, no allocation.
#[allow(clippy::too_many_arguments)]
fn intent_lid_bias(c: &Ctx, d: &crate::hazards::defs::LidGridDef, seen: &[LidState; MAX_LIDS_PER_GRID], ii: i32, x: i32, z: i32, current: i32, under: i32) -> i64 {
    match c.intent.code {
        ic::GO_REGION => {
            let r = (c.intent.arg.max(0) as usize).min(8);
            let (ux, uz) = REGION_DIRS[r];
            let reach = (d.mid() * d.pitch()) as i64 * 2 / 3;
            let gx = d.origin_x + div_round(ux as i64 * reach, 1000) as i32;
            let gz = d.origin_z + div_round(uz as i64 * reach, 1000) as i32;
            dist2d(x, z, gx, gz)
        }
        ic::HOLD_GROUND => {
            let mut b = dist2d(x, z, c.s.pos.x, c.s.pos.z) / 2;
            if ii == under {
                b -= 1500;
            }
            if ii == current {
                b -= 800;
            }
            b
        }
        ic::HUNT => match rival_slot(c) {
            Some(t) => {
                let m = c.w.players[t].m;
                dist2d(x, z, m.pos.x, m.pos.z)
            }
            None => 0,
        },
        ic::BAIT => match rival_slot(c) {
            Some(t) => {
                let m = c.w.players[t].m;
                let mut b = dist2d(x, z, m.pos.x, m.pos.z) / 2;
                if trap_next_to(d, seen, ii) {
                    b -= 900;
                }
                b
            }
            None => 0,
        },
        ic::TAKE_SHELF if c.intent.arg == 0 && ii == under => -1200,
        _ => 0,
    }
}

/// Is there a lid grid whose top is below grid `gi`'s (a lower shelf to drop to)?
fn has_grid_below(hz: &Hazards, gi: usize) -> bool {
    let n = hz.count(HazardType::LidFlip).min(4);
    let top = hz.lid_grid(gi).top;
    let mut g = 0;
    while g < n {
        if hz.lid_grid(g).top < top - 500 {
            return true;
        }
        g += 1;
    }
    false
}

/// The nearest open (not solid) lid on this grid, if any.
fn nearest_open_lid(c: &Ctx, d: &crate::hazards::defs::LidGridDef, seen: &[LidState; MAX_LIDS_PER_GRID]) -> Option<(i32, i32)> {
    let count = (d.count() as usize).min(MAX_LIDS_PER_GRID);
    let mut best: Option<(i32, i32)> = None;
    let mut best_d = i64::MAX;
    let mut i = 0;
    while i < count {
        if !lid::lid_solid(seen[i]) {
            let (x, _, z) = d.lid_center(i as i32);
            let dd = dist2d(x, z, c.s.pos.x, c.s.pos.z);
            if dd < best_d {
                best_d = dd;
                best = Some((x, z));
            }
        }
        i += 1;
    }
    best
}

/// HUNT / BAIT finisher: grounded, quarry within 1.4 m and standing on (or next to) a lit / warned / open lid → dive
/// at it. Returns the command, or `None` to keep the normal plan.
fn hunt_dive(c: &Ctx, d: &crate::hazards::defs::LidGridDef, seen: &[LidState; MAX_LIDS_PER_GRID]) -> Option<InputCmd> {
    let t = rival_slot(c)?;
    if !c.s.has(flag::GROUNDED) {
        return None;
    }
    let m = c.w.players[t].m;
    if (m.pos.y - c.s.pos.y).abs() > 400 || dist2d(m.pos.x, m.pos.z, c.s.pos.x, c.s.pos.z) > 1400 {
        return None;
    }
    let their = d.lid_under(m.pos.x, m.pos.y, m.pos.z);
    if their < 0 || (their as usize) >= MAX_LIDS_PER_GRID {
        return None;
    }
    if seen[their as usize] == LidState::Idle && !trap_next_to(d, seen, their) {
        return None;
    }
    let mut cmd = steer_to(&c.s, m.pos.x, m.pos.z, 0);
    cmd.buttons |= DIVE_PRESSED | DIVE_HELD;
    Some(cmd)
}
