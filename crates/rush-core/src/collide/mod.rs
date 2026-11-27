//! Collision kit (doc 19 P1.2): OBB, vertical convex prism, sphere and capsule colliders from the map blob, queried by
//! the upright player capsule. [`Scene`] is rush-core's `IMotorWorld` (`Shared/IMotorWorld.cs`): the five queries
//! keep the C# meanings:
//!
//! | C# `IMotorWorld` | rush-core |
//! |---|---|
//! | `CapsuleSweep(feet, r, h, dir, max, out hit)` | [`Scene::capsule_sweep`] |
//! | `Raycast(origin, dir, max, out hit)` | [`Scene::raycast`] |
//! | `ComputePenetration(feet, r, h, out corr)` | [`Scene::penetration`] |
//! | `BeginTick(tick)` | `world::pose_scene` (fills the per-tick poses of a `Scene`) |
//! | `SurfaceDelta(id, feet, out delta)` | [`Scene::surface_delta`] |
//!
//! **Sweep method** (P1 prompt C.3): swept-AABB grid broadphase → samples every ≤ 200 mm along the move → closest-
//! point overlap tests (segment vs shape, exact for every shape except tilted boxes, which use a bounded ternary
//! search) → 8-step bisection of the time of impact → the normal from the closest features at that point. All loops
//! are bounded. Like PhysX `CapsuleCast`, colliders the capsule already overlaps at the start are ignored (the motor
//! depenetrates first).

pub mod capsule;
pub mod grid;
pub mod obb;
pub mod prism;
pub mod sphere;
pub mod sweep;

use crate::mapblob::{dyn_kind, shape, Collider, MapView};
use crate::vec::IVec3;

/// Sub-millimetres per mm used inside distance queries.
pub const S: i64 = 16;
/// Longest sweep sample step (mm).
pub const SUBSTEP_MM: i64 = 200;
/// Most samples per sweep (a 12.8 m sweep; longer sweeps use longer steps).
pub const MAX_SUBSTEPS: i64 = 64;
/// Time-of-impact bisection steps.
pub const TOI_BISECT: u32 = 6; // P2 0.2: 8 → 6 (30/30 C# traces still pass at 30 Hz; 4 and 5 fail Sandbox-mallet)
/// Most moving platforms / doors a map may have.
pub const MAX_PLATFORMS: usize = 16;
pub const MAX_DOORS: usize = 16;
/// Most lids / tiles / falling blocks (solid bitsets).
pub const MAX_LIDS: usize = 256;
pub const MAX_TILES: usize = 64;
pub const MAX_BLOCKS: usize = 64;

/// The upright capsule's axis segment (sub-mm): (x, z) and the y range of the sphere centres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seg {
    pub x: i64,
    pub z: i64,
    pub y0: i64,
    pub y1: i64,
}

impl Seg {
    /// Axis of the capsule with feet at `f` (sub-mm), radius `r` and height `h` (mm).
    #[inline]
    pub fn of(f: [i64; 3], r: i32, h: i32) -> Seg {
        Seg { x: f[0], z: f[2], y0: f[1] + r as i64 * S, y1: f[1] + (h - r) as i64 * S }
    }

    #[inline]
    pub fn shifted(&self, off: IVec3) -> Seg {
        Seg { x: self.x - off.x as i64 * S, z: self.z - off.z as i64 * S, y0: self.y0 - off.y as i64 * S, y1: self.y1 - off.y as i64 * S }
    }
}

/// Closest features of a segment and a shape's core (the shape minus its own radius `core_r`, sub-mm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Near {
    /// Squared distance segment ↔ core (sub-mm²).
    pub gap2: i64,
    pub core: [i64; 3],
    pub seg: [i64; 3],
    pub core_r: i64,
}

/// A query hit (`MotorHit`): distance (mm), contact point (mm), normal (Q15), surface id (−1 = static).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub distance: i64,
    pub point: IVec3,
    pub normal: IVec3,
    pub surface: i32,
    pub collider: u32,
}

/// Work counters per scene (feature `counters`); zero-sized otherwise.
#[derive(Default, Debug)]
pub struct Counters {
    #[cfg(feature = "counters")]
    pub c: core::cell::Cell<[u32; 6]>,
}

/// Counter slots.
pub mod ctr {
    pub const NARROW: usize = 0;
    pub const SUBSTEPS: usize = 1;
    pub const SLIDES: usize = 2;
    pub const BISECT: usize = 3;
    pub const BOT_RAYS: usize = 4;
    pub const SWEEPS: usize = 5;
}

/// Process-wide totals since the last [`take_tick_counters`] (feature `counters`; off-chain runners only).
#[cfg(feature = "counters")]
pub static TOTALS: [core::sync::atomic::AtomicU32; 6] = [const { core::sync::atomic::AtomicU32::new(0) }; 6];

/// Takes (and zeroes) the totals counted since the last call: one `step()` = one tick when called after each step.
pub fn take_tick_counters() -> [u32; 6] {
    #[cfg(feature = "counters")]
    {
        let mut o = [0u32; 6];
        for (k, v) in o.iter_mut().enumerate() {
            *v = TOTALS[k].swap(0, core::sync::atomic::Ordering::Relaxed);
        }
        o
    }
    #[cfg(not(feature = "counters"))]
    {
        [0; 6]
    }
}

impl Counters {
    #[inline]
    pub fn add(&self, _k: usize, _n: u32) {
        #[cfg(feature = "counters")]
        {
            let mut a = self.c.get();
            a[_k] = a[_k].saturating_add(_n);
            self.c.set(a);
            TOTALS[_k].fetch_add(_n, core::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn get(&self) -> [u32; 6] {
        #[cfg(feature = "counters")]
        {
            self.c.get()
        }
        #[cfg(not(feature = "counters"))]
        {
            [0; 6]
        }
    }

    pub fn reset(&self) {
        #[cfg(feature = "counters")]
        self.c.set([0; 6]);
    }
}

/// Per-tick surface motions (filled by `world::pose_scene` from the hazards).
#[derive(Clone, Copy, Debug, Default)]
pub struct SurfaceMotion {
    /// 0 none, 1 platform (linear delta), 2 turn table (rotation), 3 conveyor (belt delta).
    pub kind: u8,
    pub delta: IVec3,
    /// Turn table: centre and phases at t − 1 and t (Q16 turns).
    pub center: IVec3,
    pub p0: i32,
    pub p1: i32,
}

/// Most moving surfaces.
pub const MAX_SURFACES: usize = 16;

/// The posed collision world for one tick (rush-core's `IMotorWorld`).
pub struct Scene<'m> {
    pub map: MapView<'m>,
    pub platform_off: [IVec3; MAX_PLATFORMS],
    pub door_off: [IVec3; MAX_DOORS],
    pub lid_solid: [u64; MAX_LIDS / 64],
    pub tile_solid: [u64; MAX_TILES / 64],
    pub block_solid: [u64; MAX_BLOCKS / 64],
    pub surfaces: [SurfaceMotion; MAX_SURFACES],
    pub counters: Counters,
    /// Per-tick memo of lid states (P2 0.2): the scene pose and every bot ask for the same (grid, t) many times.
    pub lid_cache: core::cell::RefCell<LidCache>,
    /// Broadphase memo (P2 0.2): the raw grid candidates of an inflated query box, reused by queries inside it.
    pub bp_cache: core::cell::RefCell<BroadCache>,
    /// This tick's seeded hazard phases (filled by `world::pose_scene`).
    pub phases: crate::hazards::PhaseTable,
    /// Bot route directory (offset / section / length per route, section start heights), built on first use
    /// (P2 0.2: `nav::route` walked every earlier route on each call).
    pub routes: core::cell::RefCell<RouteTable>,
    /// Rolling-ball kinematics of this round (`balls_n` = count, 255 = more than [`MAX_BALLK`]: computed per use).
    pub balls: [crate::hazards::BallK; MAX_BALLK],
    pub balls_n: u8,
    /// Deterministic work meter (P2 0.2 step 5): units of ≈ 100 sBPF CU spent by queries / bot probes, and the
    /// limit for the current player (`u32::MAX` = none). Counted, never `sol_remaining_compute_units`.
    pub work: core::cell::Cell<u32>,
    pub work_cap: core::cell::Cell<u32>,
    /// Inscribed circles of the last prisms queried: (collider + 1, centroid x, z, r_in²), sub-mm (P2 0.2).
    pub prism_in: core::cell::Cell<[(u32, i64, i64, i64); 2]>,
    /// P4 Chaos Drops: this tick's Lid Frenzy starts (hazard t30) and args, `frenzy_n` of them (filled by
    /// `world::pose_scene` from `World::drop_queue`); applied over grid `drops::TOP_GRID` in [`Scene::lid_states`], so
    /// the collision pose and every bot see the same lids.
    pub frenzy_t30: [i64; 4],
    pub frenzy_arg: [u8; 4],
    pub frenzy_n: u8,
}

/// Balls whose kinematics a `Scene` keeps.
pub const MAX_BALLK: usize = 8;

/// See [`Scene::routes`]. `n = 255` = not built.
#[derive(Clone, Copy)]
pub struct RouteTable {
    pub built: bool,
    pub count: u8,
    pub off: [u16; 64],
    pub section: [i16; 64],
    pub pts: [u8; 64],
    /// Lowest first-waypoint y of each section (i32::MAX = no route), and how many sections exist.
    pub sec_start: [i32; 32],
    pub sec_count: u8,
    /// C1: memo of `nav::usable` (bit per route), filled per section: bit `s` of `use_sec` = section `s` filled.
    pub use_sec: u32,
    pub usable: u64,
}

impl Default for RouteTable {
    fn default() -> Self {
        RouteTable { built: false, count: 0, off: [0; 64], section: [0; 64], pts: [0; 64], sec_start: [i32::MAX; 32], sec_count: 0, use_sec: 0, usable: 0 }
    }
}

/// (grid, t30) entries a [`LidCache`] keeps: the scene's t and the three bot tiers' look-behind lags.
pub const LID_CACHE: usize = 4;

/// Bytes of one packed lid-state entry.
pub const LID_PACKED: usize = crate::hazards::lid::MAX_LIDS_PER_GRID.div_ceil(2);

/// [`LID_CACHE`] (grid, t30) entries of [`crate::hazards::lid::states`].
#[derive(Clone, Copy)]
pub struct LidCache {
    pub key: [(i32, i64); LID_CACHE],
    /// Two states per byte (low nibble = even lid).
    pub states: [[u8; LID_PACKED]; LID_CACHE],
    pub next: u8,
}

impl Default for LidCache {
    fn default() -> Self {
        LidCache { key: [(-1, 0); LID_CACHE], states: [[0; LID_PACKED]; LID_CACHE], next: 0 }
    }
}

/// The raw (pre fine-filter) grid + global candidates of the box `[mn, mx]`; `valid` false = empty.
#[derive(Clone, Copy, Default)]
pub struct BroadCache {
    pub valid: bool,
    pub mn: IVec3,
    pub mx: IVec3,
    pub raw: Bits,
}

/// Bitset over collider indices.
pub type Bits = [u64; crate::mapblob::MAX_COLLIDERS / 64];

impl<'m> Scene<'m> {
    /// A scene with everything solid and nothing moved (static worlds, tests).
    pub fn new(map: MapView<'m>) -> Scene<'m> {
        Scene {
            map,
            platform_off: [IVec3::ZERO; MAX_PLATFORMS],
            door_off: [IVec3::ZERO; MAX_DOORS],
            lid_solid: [u64::MAX; MAX_LIDS / 64],
            tile_solid: [u64::MAX; MAX_TILES / 64],
            block_solid: [u64::MAX; MAX_BLOCKS / 64],
            surfaces: [SurfaceMotion::default(); MAX_SURFACES],
            counters: Counters::default(),
            lid_cache: core::cell::RefCell::new(LidCache::default()),
            bp_cache: core::cell::RefCell::new(BroadCache::default()),
            phases: crate::hazards::PhaseTable::default(),
            routes: core::cell::RefCell::new(RouteTable::default()),
            balls: [crate::hazards::BallK::default(); MAX_BALLK],
            balls_n: 255,
            work: core::cell::Cell::new(0),
            work_cap: core::cell::Cell::new(u32::MAX),
            prism_in: core::cell::Cell::new([(0, 0, 0, 0); 2]),
            frenzy_t30: [0; 4],
            frenzy_arg: [0; 4],
            frenzy_n: 0,
        }
    }

    /// True when (x, z) (sub-mm) lies strictly inside prism collider `ci`'s inscribed circle (so inside the polygon).
    fn prism_surely_inside(&self, ci: u32, c: &Collider, x: i64, z: i64) -> bool {
        let mut t = self.prism_in.get();
        let e = if t[0].0 == ci + 1 {
            t[0]
        } else if t[1].0 == ci + 1 {
            t[1]
        } else {
            let n = c.prism_n.min(crate::mapblob::MAX_PRISM_VERTS as u32);
            if n == 0 {
                return false;
            }
            let (mut sx, mut sz) = (0i64, 0i64);
            let mut k = 0;
            while k < n {
                let v = self.map.prism_vertex(c, k);
                sx += v.0 as i64;
                sz += v.1 as i64;
                k += 1;
            }
            let (cx, cz) = (crate::fx::idiv(sx * S, n as i64), crate::fx::idiv(sz * S, n as i64));
            // r_in = min over edges of the centroid's depth below the edge plane (sub-mm), floored, minus 1
            let mut rin = i64::MAX;
            let mut k = 0;
            while k < n {
                let (_, _, nx, nz, off) = self.map.prism_vertex(c, k);
                let depth_q = off * S - (nx as i64 * cx + nz as i64 * cz); // sub-mm · Q15, > 0 inside
                rin = rin.min(depth_q.div_euclid(crate::fx::ONE_Q15 as i64) - 1);
                k += 1;
            }
            let e = (ci + 1, cx, cz, if rin > 0 { rin * rin } else { -1 });
            t[1] = t[0];
            t[0] = e;
            self.prism_in.set(t);
            e
        };
        let (dx, dz) = (x - e.1, z - e.2);
        e.3 > 0 && dx * dx + dz * dz < e.3
    }

    /// Spends `units` of the work meter; false once the current limit is passed (then queries report nothing).
    #[inline]
    pub fn spend(&self, units: u32) -> bool {
        let w = self.work.get().saturating_add(units);
        self.work.set(w);
        w <= self.work_cap.get()
    }

    /// The current limit is passed.
    #[inline]
    pub fn over(&self) -> bool {
        self.work.get() > self.work_cap.get()
    }

    /// The round's hazards with this tick's phase table (= `World::hazards`, same values, cheaper decodes).
    pub fn hz<'s>(&'s self, w: &crate::world::World) -> crate::hazards::Hazards<'s> {
        let mut h = w.hazards(&self.map);
        h.ph = Some(&self.phases);
        h
    }

    /// Resets `self` to `Scene::new(map)` in place (no 3 KB temporary: sBPF stack frames are 4 KB).
    pub fn reset(&mut self, map: MapView<'m>) {
        self.map = map;
        self.platform_off = [IVec3::ZERO; MAX_PLATFORMS];
        self.door_off = [IVec3::ZERO; MAX_DOORS];
        self.lid_solid = [u64::MAX; MAX_LIDS / 64];
        self.tile_solid = [u64::MAX; MAX_TILES / 64];
        self.block_solid = [u64::MAX; MAX_BLOCKS / 64];
        self.surfaces = [SurfaceMotion::default(); MAX_SURFACES];
        self.counters.reset();
        {
            let mut c = self.lid_cache.borrow_mut();
            c.key = [(-1, 0); LID_CACHE];
            c.next = 0;
        }
        self.bp_cache.borrow_mut().valid = false;
        self.phases.ok = false;
        {
            let mut r = self.routes.borrow_mut();
            r.built = false;
            r.use_sec = 0;
            r.usable = 0;
        }
        self.balls_n = 255;
        self.work.set(0);
        self.work_cap.set(u32::MAX);
        self.prism_in.set([(0, 0, 0, 0); 2]);
        self.frenzy_n = 0;
    }

    /// `lid::states(d, t)` for lid grid `g` of this tick's hazards, memoised (same values, computed once per key).
    pub fn lid_states(&self, g: usize, d: &crate::hazards::defs::LidGridDef, t: i64, out: &mut [crate::hazards::lid::LidState; crate::hazards::lid::MAX_LIDS_PER_GRID]) {
        let key = (g as i32, t);
        let mut c = self.lid_cache.borrow_mut();
        let mut e = 0;
        while e < LID_CACHE {
            if c.key[e] == key {
                let st = &c.states[e];
                let mut i = 0;
                while i < crate::hazards::lid::MAX_LIDS_PER_GRID {
                    out[i] = crate::hazards::lid::LidState::from_u8((st[i / 2] >> ((i & 1) * 4)) & 0xF);
                    i += 1;
                }
                return;
            }
            e += 1;
        }
        let mut scratch = [0u8; crate::hazards::lid::MAX_LIDS_PER_GRID];
        crate::hazards::lid::states(d, t, out, &mut scratch);
        if g == crate::drops::TOP_GRID && self.frenzy_n > 0 {
            self.apply_frenzy(d, t, out);
        }
        let slot = c.next as usize % LID_CACHE;
        c.key[slot] = key;
        let mut i = 0;
        while i < crate::hazards::lid::MAX_LIDS_PER_GRID {
            let b = &mut c.states[slot][i / 2];
            *b = (*b & !(0xF << ((i & 1) * 4))) | ((out[i] as u8) << ((i & 1) * 4));
            i += 1;
        }
        c.next = c.next.wrapping_add(1);
    }

    /// Lid Frenzy over the schedule's states (P4; part of the memo: the frenzy set is fixed for this tick's scene).
    fn apply_frenzy(&self, d: &crate::hazards::defs::LidGridDef, t: i64, out: &mut [crate::hazards::lid::LidState; crate::hazards::lid::MAX_LIDS_PER_GRID]) {
        let n = (d.count() as usize).min(crate::hazards::lid::MAX_LIDS_PER_GRID);
        let mut f = 0;
        while f < self.frenzy_n as usize && f < 4 {
            let s0 = self.frenzy_t30[f];
            if t >= s0 && t < s0 + crate::drops::duration(crate::drops::kind::LID_FRENZY) as i64 {
                let mut lid = 0;
                while lid < n {
                    if let Some(st) = crate::drops::frenzy_state(d, lid as i32, s0, self.frenzy_arg[f], t) {
                        out[lid] = crate::drops::overlay(out[lid], st);
                    }
                    lid += 1;
                }
            }
            f += 1;
        }
    }

    /// Collider `i` posed for this tick and its pose offset, or `None` when it is switched off.
    #[inline]
    pub fn posed(&self, i: u32) -> Option<(Collider, IVec3)> {
        let c = self.map.collider(i);
        let k = c.dyn_index as usize;
        let bit = |b: &[u64], k: usize| k / 64 < b.len() && (b[k / 64] >> (k % 64)) & 1 == 1;
        let off = match c.dyn_kind {
            dyn_kind::PLATFORM => self.platform_off.get(k).copied().unwrap_or(IVec3::ZERO),
            dyn_kind::DOOR => self.door_off.get(k).copied().unwrap_or(IVec3::ZERO),
            dyn_kind::LID => {
                if !bit(&self.lid_solid, k) {
                    return None;
                }
                IVec3::ZERO
            }
            dyn_kind::TILE => {
                if !bit(&self.tile_solid, k) {
                    return None;
                }
                IVec3::ZERO
            }
            dyn_kind::BLOCK => {
                if !bit(&self.block_solid, k) {
                    return None;
                }
                IVec3::ZERO
            }
            _ => IVec3::ZERO,
        };
        Some((c, off))
    }

    /// Collider `i`'s pose offset for this tick, or `None` when switched off (= [`Self::posed`] without the decode).
    #[inline]
    pub fn pose_of(&self, dk: u8, k: u16) -> Option<IVec3> {
        let k = k as usize;
        let bit = |b: &[u64], k: usize| k / 64 < b.len() && (b[k / 64] >> (k % 64)) & 1 == 1;
        match dk {
            dyn_kind::PLATFORM => Some(self.platform_off.get(k).copied().unwrap_or(IVec3::ZERO)),
            dyn_kind::DOOR => Some(self.door_off.get(k).copied().unwrap_or(IVec3::ZERO)),
            dyn_kind::LID => bit(&self.lid_solid, k).then_some(IVec3::ZERO),
            dyn_kind::TILE => bit(&self.tile_solid, k).then_some(IVec3::ZERO),
            dyn_kind::BLOCK => bit(&self.block_solid, k).then_some(IVec3::ZERO),
            _ => Some(IVec3::ZERO),
        }
    }

    /// Closest features between the capsule axis `s` and collider `c` posed at `off`.
    #[inline]
    pub fn near(&self, c: &Collider, off: IVec3, s: &Seg) -> Near {
        self.counters.add(ctr::NARROW, 1);
        // work units ≈ sBPF CU / 100 (measured per shape, P2 0.2)
        let mut prism_inside = false;
        let units = match c.kind {
            shape::OBB => {
                if c.flags & 1 != 0 {
                    3
                } else {
                    15
                }
            }
            shape::PRISM => {
                let ls = s.shifted(off);
                if self.prism_surely_inside(c.prism_off, c, ls.x, ls.z) {
                    prism_inside = true;
                    2
                } else {
                    4 + c.prism_n
                }
            }
            _ => 3,
        };
        if !self.spend(units) {
            return Near { gap2: i64::MAX, core: [0; 3], seg: [0; 3], core_r: 0 };
        }
        let ls = s.shifted(off);
        let mut n = match c.kind {
            shape::OBB => obb::near(c, &ls),
            shape::PRISM if prism_inside => prism::near_from(c, &ls, (ls.x, ls.z, 0)),
            shape::PRISM => prism::near(&self.map, c, &ls),
            shape::SPHERE => sphere::near(c, &ls),
            _ => capsule::near(c, &ls),
        };
        let o = [off.x as i64 * S, off.y as i64 * S, off.z as i64 * S];
        n.core = [n.core[0] + o[0], n.core[1] + o[1], n.core[2] + o[2]];
        n.seg = [n.seg[0] + o[0], n.seg[1] + o[1], n.seg[2] + o[2]];
        n
    }

    /// `IMotorWorld.SurfaceDelta`: how surface `id` moves a rider whose feet are at `feet` this tick (mm).
    pub fn surface_delta(&self, id: i32, feet: IVec3) -> Option<IVec3> {
        if id < 0 || id as usize >= MAX_SURFACES {
            return None;
        }
        let m = &self.surfaces[id as usize];
        match m.kind {
            1 | 3 => Some(m.delta),
            2 => {
                let (dx, dz) = crate::hazards::turn_table_carry(m.center, m.p0, m.p1, feet.x, feet.z);
                Some(IVec3::new(dx, 0, dz))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
