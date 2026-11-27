//! `rc_hazards` vector (the phone's 2D board): the FFI build's records on fixed inputs must match the golden file
//! `tests/hazards_v1.txt`, which `tests/hazards-wasm.mjs` checks against the WASM build too (same `abi.rs`, two
//! targets). Cases: every map blob in `maps/`, 12 bots, 30 Hz, hazard seeds 1..=3; the records are read every 45
//! ticks over 900 ticks (null inputs), FNV-1a 64 over all of them. Regenerate (only for an intended change):
//! `HAZARDS_GEN=1 cargo test -p rush-core-ffi --test hazards`.
use rush_core_ffi::*;

const TICKS: u32 = 900;
const EVERY: u32 = 45;

fn fnv(h: &mut u64, b: &[u8]) {
    for &x in b {
        *h ^= x as u64;
        *h = h.wrapping_mul(0x100_0000_01b3);
    }
}

fn case(map: &[u8], seed: u64) -> (u64, u32) {
    let mut cfg = [0u8; 24];
    cfg[0..4].copy_from_slice(&30u32.to_le_bytes());
    cfg[4..8].copy_from_slice(&0xFFFu32.to_le_bytes());
    cfg[8..12].copy_from_slice(&0xFFFu32.to_le_bytes());
    cfg[16..24].copy_from_slice(&seed.to_le_bytes());
    let h = unsafe { rc_init(map.as_ptr(), map.len() as u32, cfg.as_ptr()) };
    assert!(h >= 0);
    let mut d = 0xcbf2_9ce4_8422_2325u64;
    let mut recs = 0;
    let mut out = vec![0u8; 24 * 512];
    for t in 0..=TICKS {
        if t % EVERY == 0 {
            let n = unsafe { rc_hazards(h, out.as_mut_ptr(), out.len() as u32) };
            fnv(&mut d, &n.to_le_bytes());
            fnv(&mut d, &out[..n as usize * 24]);
            recs += n;
        }
        unsafe { rc_step(h, core::ptr::null()) };
    }
    rc_free(h);
    (d, recs)
}

#[test]
fn rc_hazards_matches_the_golden_file() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files: Vec<_> = std::fs::read_dir(root.join("maps")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "mapblob")).collect();
    files.sort();
    let mut text = String::from("# rc_hazards v1: map seed records fnv64 (crates/rush-core-ffi/tests/hazards.rs)\n");
    for p in &files {
        let b = std::fs::read(p).unwrap();
        for seed in 1..=3u64 {
            let (d, n) = case(&b, seed);
            text += &format!("{} {seed} {n} {d:016x}\n", p.file_stem().unwrap().to_string_lossy());
        }
    }
    let gold = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/hazards_v1.txt");
    if std::env::var("HAZARDS_GEN").is_ok() {
        std::fs::write(&gold, &text).unwrap();
    }
    let want = std::fs::read_to_string(&gold).expect("tests/hazards_v1.txt (HAZARDS_GEN=1 to write)");
    assert_eq!(text, want, "rc_hazards records changed");
    assert!(text.lines().skip(1).any(|l| l.split(' ').nth(2) != Some("0")), "no records at all");
}
