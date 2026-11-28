//! A6 devnet (Phase F step 4): offline byte-exact replay of an R5 / devnet match from its recorded dumps.
//! Inputs per match: `m<i>-replay.json` (the gateway's `/replay` record: seed, setup, per beat the applied intent
//! records, drop_cut, drop kinds, start tick) and `m<i>-gates.bin` (the driver's `R5GV1` dump, gunzipped: per gate
//! beat i32, gate tick u32, len u32, the chain World bytes read from the rollup at that gate).
//! The gateway's preview engine (`arena_gateway::sim::Sim`, read-only) is set up from the seed alone and stepped beat by
//! beat with the recorded intents and drops; after every beat its World bytes must equal the chain's gate World bytes
//! (not only the hash) and its tick the gate tick. Run: `bash scripts/a6-replay-check.sh <run dir>...`.
use arena_gateway::sim::{MapSet, MatchSetup, Sim};
use std::collections::BTreeMap;
use std::sync::Arc;

fn gates(d: &[u8]) -> BTreeMap<i32, (u32, Vec<u8>)> {
    assert_eq!(&d[..8], b"R5GV1\0\0\0", "gates dump magic");
    let (mut o, mut out) = (8usize, BTreeMap::new());
    while o < d.len() {
        let beat = i32::from_le_bytes(d[o..o + 4].try_into().unwrap());
        let tick = u32::from_le_bytes(d[o + 4..o + 8].try_into().unwrap());
        let n = u32::from_le_bytes(d[o + 8..o + 12].try_into().unwrap()) as usize;
        out.insert(beat, (tick, d[o + 12..o + 12 + n].to_vec()));
        o += 12 + n;
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let maps = Arc::new(MapSet::load(std::path::Path::new(&args[1])).expect("maps dir"));
    let mut failed = 0;
    for pair in args[2..].chunks(2) {
        let (rj, gb) = (&pair[0], &pair[1]);
        let r: serde_json::Value = serde_json::from_slice(&std::fs::read(rj).expect("replay json")).expect("json");
        let g = gates(&std::fs::read(gb).expect("gates dump"));
        let seed: [u8; 32] = hex::decode(r["seed"].as_str().unwrap()).unwrap().try_into().unwrap();
        let agent_mask = r["setup"]["agent_mask"].as_u64().unwrap() as u16;
        let final_alive = r["setup"]["final_alive"].as_u64().map(|v| v as u16);
        let mut sim = Sim::new_match(maps.clone(), MatchSetup { seed, agent_mask, final_alive });
        let beats = r["beats"].as_array().unwrap();
        let (mut ok, mut bad, mut missing): (u32, Option<String>, Vec<i32>) = (0, None, Vec::new());
        // gate -1 (`Arena.beat − 1` before beat 0): the chain's start World, from the seed alone
        let start_ok = match g.get(&-1) {
            Some((t, w)) => {
                if sim.to_bytes() != *w || sim.w.tick != *t {
                    bad = Some("the start World (gate -1) differs".into());
                }
                true
            }
            None => false,
        };
        for b in beats {
            let beat = b["beat"].as_i64().unwrap() as i32;
            if b.get("reload").is_some_and(|v| !v.is_null()) {
                bad = Some(format!("beat {beat}: the gateway reloaded the chain World (P0) here"));
                break;
            }
            let start = b["start_tick"].as_u64().unwrap() as u32;
            if sim.w.tick != start {
                bad = Some(format!("beat {beat}: start tick {} vs recorded {start}", sim.w.tick));
                break;
            }
            let raw = hex::decode(b["intents"].as_str().unwrap()).unwrap();
            let rec: [[u8; 2]; 12] = core::array::from_fn(|s| [raw[2 * s], raw[2 * s + 1]]);
            sim.drops = hex::decode(b["drops"].as_str().unwrap_or("")).unwrap();
            sim.drop_cut = b["drop_cut"].as_u64().unwrap_or(0) as usize;
            sim.set_records(rec);
            sim.run_beat(|_, _| {});
            // a gate the driver did not catch: the replay steps on (its intents are in the record), nothing to compare
            let Some((gt, gw)) = g.get(&beat) else {
                missing.push(beat);
                continue;
            };
            if sim.to_bytes() != *gw || sim.w.tick != *gt {
                bad = Some(format!("beat {beat}: World bytes differ at the gate (replay tick {}, chain gate tick {gt}, replay hash {:016x})", sim.w.tick, sim.hash()));
                break;
            }
            ok += 1;
        }
        if bad.is_none() && !missing.is_empty() {
            bad = Some(format!("{ok} beat gates byte-exact, but beats {missing:?} have no chain gate in the dump (not compared)"));
        }
        if bad.is_none() && ok as usize + start_ok as usize != g.len() {
            bad = Some(format!("{ok} beats replayed but the dump holds {} gates", g.len()));
        }
        match bad {
            None => println!("{rj}: replay = chain World bytes at the start{} + all {ok} beat gates ({} dumped); DONE at tick {}, champion slot {}, hash {:016x}", if start_ok { "" } else { " (not dumped)" }, g.len(), sim.w.tick, sim.w.dir.champion, sim.hash()),
            Some(e) => {
                failed += 1;
                println!("{rj}: MISMATCH {e}");
            }
        }
    }
    std::process::exit(if failed == 0 { 0 } else { 1 });
}
