
// ---- c1-diff hooks appended to the pre-C1 nav.rs by rush-sim/c1-diff/run.sh (not part of commit 54ea903) ----
pub(super) fn diag_hazard_seq(c: &Ctx, probes: &[[i32; 6]], out: &mut [bool]) {
    let mut k = 0;
    while k < probes.len() {
        let p = probes[k];
        out[k] = hazard_at(c, p[0], p[1], p[2], p[3] as i64, p[4], p[5]);
        k += 1;
    }
}
pub(super) fn diag_ball_near(c: &Ctx, x: i32, y: i32, z: i32, t60: i64, margin: i32) -> bool {
    ball_near(c, x, y, z, t60, margin)
}
pub(super) fn diag_best_route(c: &Ctx, section: i32, p: u8) -> u8 {
    best_route(c, section, p)
}
/// the 54ea903 `ball_near` loop body for one lane (verbatim)
pub(super) fn diag_ball_lane(bk: &hazards::BallK, x: i32, y: i32, z: i32, t60: i64, reach: i64) -> bool {
    let d = bk;
    let alive = bk.alive.min(16);
    let mut j = 0;
    while j < alive {
        match bk.pos(t60, j) {
            None => break,
            Some((p, _)) => {
                if (p.y - (y + 500)).abs() <= d.radius + 900 {
                    let (dx, dz) = ((x - p.x) as i64, (z - p.z) as i64);
                    if dx * dx + dz * dz < reach * reach {
                        return true;
                    }
                }
            }
        }
        j += 1;
    }
    false
}
pub(super) fn diag_usable(c: &Ctx, i: usize) -> bool {
    match route(c, i) {
        Some(r) => usable(c, &r),
        None => false,
    }
}
