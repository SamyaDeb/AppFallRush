//! `rush-sim`: the headless rush-core runner (P1 prompt I).
//!
//! ```text
//! rush-sim mapblob build <in.mapjson> <out.mapblob> | inspect <blob> | hash <blob> | synth <flat|course> <out>
//! rush-sim movement gen | table
//! rush-sim vectors gen [--dir <dir>] [--intents] | check [--dir <dir>] [--intents]
//! rush-sim run --map <blob> --seed <hex> --rate <15|20|30> --bots 12 [--rounds all] [--json]
//! rush-sim trace replay <trace.json> --map <blob> [--rate R]
//! rush-sim qa <blob> --runs N --rate R [--json]
//! rush-sim qa --intents [--runs N] [--map <name>] [--json <out>]
//! rush-sim duel-probe [--maps <dir>] [--budget W] <W3PV1 dump.bin>…   (Phase E gate 0)
//! ```

mod c1;
mod counters;
mod duel_probe;
mod hazcmp;
mod mapjson;
mod movement;
mod qa;
mod qa_intents;
mod replay;
mod trace;
mod vectors_cmd;

use std::path::PathBuf;

pub fn repo_root() -> PathBuf {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    here.parent().unwrap().parent().unwrap().to_path_buf()
}

pub fn sha256_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

pub fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let code = match a.as_slice() {
        ["mapblob", rest @ ..] => mapblob_cmd(rest),
        ["movement", "gen", ..] => movement::gen(&args),
        ["movement", "table", ..] => movement::table(&args),
        ["hazard", "compare", ..] => hazcmp::compare(&args),
        ["trace", ..] => trace::cmd(&args),
        ["ffi-expect", ..] => ffi_expect(),
        ["c1", ..] => c1::cmd(&args),
        ["counters", ..] => counters::cmd(&args),
        ["probe", ..] => counters::probe_cmd(&args),
        ["player-counters", ..] => counters::player_cmd(&args),
        ["qa", "--intents", ..] => qa_intents::qa_intents(&args),
        ["qa", ..] => qa::qa(&args),
        ["run", ..] => qa::run(&args),
        ["soak", ..] => qa::soak(&args),
        ["replay", ..] => replay::cmd(&args),
        ["final-qa", ..] => qa::final_qa(&args),
        ["duel-probe", ..] => duel_probe::cmd(&args),
        ["final-qa-drops", ..] => qa::final_qa_drops(&args),
        ["split-check", ..] => qa::split_check(&args),
        ["vectors", "gen", ..] => vectors_cmd::gen(&args),
        ["vectors", "check", ..] => vectors_cmd::check(&args),
        _ => {
            eprintln!("usage: see the doc comment in crates/rush-sim/src/main.rs");
            2
        }
    };
    std::process::exit(code);
}

fn mapblob_cmd(a: &[&str]) -> i32 {
    use rush_core::mapblob::{builder, testmaps, MapView};
    match a {
        ["build", input, out] => {
            let text = std::fs::read_to_string(input).expect("read mapjson");
            let spec = match mapjson::parse(&text) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{input}: {e}");
                    return 1;
                }
            };
            let blob = builder::build(&spec);
            std::fs::write(out, &blob).expect("write blob");
            println!("{out} {} bytes sha256 {}", blob.len(), sha256_hex(&blob));
            0
        }
        ["synth", which, out] => {
            let spec = match *which {
                "flat" => testmaps::flat_arena_spec(),
                "course" => testmaps::motor_course_spec(),
                "race" => testmaps::race_strip_spec(),
                "goo" => testmaps::goo_tower_spec(),
                "stars" => testmaps::star_field_spec(),
                "lids" => testmaps::lid_grids_spec(),
                _ => {
                    eprintln!("unknown synthetic map {which}");
                    return 2;
                }
            };
            let blob = builder::build(&spec);
            std::fs::write(out, &blob).expect("write");
            println!("{out} {} bytes sha256 {}", blob.len(), sha256_hex(&blob));
            0
        }
        ["hash", path] => {
            let b = std::fs::read(path).expect("read");
            println!("{}  {}", sha256_hex(&b), path);
            0
        }
        ["inspect", path] => {
            let b = std::fs::read(path).expect("read");
            match MapView::new(&b) {
                Ok(m) => {
                    inspect(&m, &b);
                    0
                }
                Err(e) => {
                    eprintln!("{path}: {e:?}");
                    1
                }
            }
        }
        _ => 2,
    }
}

pub fn inspect(m: &rush_core::mapblob::MapView, b: &[u8]) {
    use rush_core::hazards::defs::HazardType;
    use rush_core::mapblob::shape;
    let mut kinds = [0u32; 5];
    let mut dyns = [0u32; 6];
    for i in 0..m.collider_count {
        let c = m.collider(i);
        kinds[c.kind as usize % 5] += 1;
        dyns[c.dyn_kind as usize % 6] += 1;
    }
    let g = m.grid_header();
    println!("name {} map_id {} mode {} variants {} kill_y {}", String::from_utf8_lossy(m.name()), m.map_id(), m.mode(), m.variants(), m.kill_y());
    println!(
        "colliders {} (obb {} prism {} sphere {} capsule {}) static {} platform {} door {} lid {} tile {} block {} global {}",
        m.collider_count, kinds[shape::OBB as usize], kinds[shape::PRISM as usize], kinds[shape::SPHERE as usize], kinds[shape::CAPSULE as usize],
        dyns[0], dyns[1], dyns[2], dyns[3], dyns[4], dyns[5], m.global_count
    );
    println!("grid cell {} origin ({},{},{}) dims {}x{}x{} non-empty cells {}", g[0], g[1], g[2], g[3], g[4], g[5], g[6], g[7]);
    println!("checkpoints {} course points {} bot words {}", m.checkpoint_count(), m.course_len(), m.bot_words());
    for v in 0..2u8 {
        let mut line = format!("hazards[{}]", if v == 0 { "A" } else { "B" });
        for t in 1..=14u8 {
            let ty = HazardType::from_u8(t).unwrap();
            let n = m.hazard_count(v, ty);
            if n > 0 {
                line += &format!(" {ty:?}x{n}");
            }
        }
        println!("{line}");
    }
    println!("bytes {} sha256 {}", b.len(), sha256_hex(b));
}

/// Expected world hashes for the Unity FFI parity test (P1FeelLabTests): each map blob, seeds 1..3, 12 players (odd
/// slots bots), 20 Hz, 200 steps with no inputs. Written to docs/proof/p1/ffi_expected.txt as `key seed hash`.
fn ffi_expect() -> i32 {
    use rush_core::config::MovementParams;
    use rush_core::mapblob::MapView;
    use rush_core::world::{self, NoHasher, StepEvents, World, MAX_PLAYERS};
    let root = repo_root();
    let mut out = String::new();
    let mut files: Vec<_> = std::fs::read_dir(root.join("maps")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "mapblob")).collect();
    files.sort();
    for p in files {
        let b = std::fs::read(&p).unwrap();
        let m = MapView::new(&b).unwrap();
        for seed in 1u64..=3 {
            let mut w = World::new(&m, 20);
            w.hazard_seed = seed;
            for s in 0..MAX_PLAYERS {
                w.add_player(&m, s, s % 2 == 1);
            }
            let mut ev = StepEvents::default();
            for _ in 0..200 {
                ev.n = 0;
                world::step(&mut w, &[None; MAX_PLAYERS], &m, &MovementParams::default(), &mut NoHasher, &mut ev);
            }
            out += &format!("{} {} {:016x}\n", p.file_stem().unwrap().to_string_lossy(), seed, w.hash());
        }
    }
    std::fs::write(root.join("docs/proof/p1/ffi_expected.txt"), &out).unwrap();
    print!("{out}");
    0
}
