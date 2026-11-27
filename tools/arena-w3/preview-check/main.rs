//! Arena W3 Phase 1 gate: the W2 gateway's preview engine (`arena_gateway::sim::Sim`, read-only, from the arena-w2
//! worktree) replays the gated matches the program played in LiteSVM (`crates/rush-core-sbf-check/tests/gated.rs`
//! `play`, dumps in `programs/target/w3-preview/*.bin`) and must produce the chain's World bytes at every gate.
//!
//! Dump: "W3PV1\0\0\0", seed [32], agent_mask u16, final_alive u16 (0 = full match), start World (u32 len + bytes),
//! then per beat: start tick u32, applied records [[u8; 2]; 12], drop_cut u8, n u8, purchase kinds [n], chain World at
//! the next gate (u32 len + bytes). The preview runs `run_beat_opts(stop_at_done = true)` (interface v1.1).
//! Run: `bash scripts/w3-preview-check.sh` (builds this file against the gateway crate under the heavy lock).
use arena_gateway::sim::{MapSet, MatchSetup, Sim};
use std::sync::Arc;

struct R<'a>(&'a [u8], usize);
impl R<'_> {
    fn take(&mut self, n: usize) -> &[u8] {
        let s = &self.0[self.1..self.1 + n];
        self.1 += n;
        s
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take(2).try_into().unwrap())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn bytes(&mut self) -> Vec<u8> {
        let n = self.u32() as usize;
        self.take(n).to_vec()
    }
    fn more(&self) -> bool {
        self.1 < self.0.len()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let maps = Arc::new(MapSet::load(std::path::Path::new(&args[1])).expect("maps dir"));
    let mut failed = 0;
    for f in &args[2..] {
        let d = std::fs::read(f).expect("dump");
        let mut r = R(&d, 0);
        assert_eq!(r.take(8), b"W3PV1\0\0\0", "{f}: magic");
        let seed: [u8; 32] = r.take(32).try_into().unwrap();
        let agent_mask = r.u16();
        let fa = r.u16();
        let setup = MatchSetup { seed, agent_mask, final_alive: if fa == 0 { None } else { Some(fa) } };
        let mut sim = Sim::new_match(maps.clone(), setup);
        let start = r.bytes();
        let mut bad: Option<String> = None;
        if sim.to_bytes() != start {
            bad = Some("start World".into());
        }
        let mut beats = 0u32;
        while bad.is_none() && r.more() {
            let start_tick = r.u32();
            let rec: Vec<u8> = r.take(24).to_vec();
            let cut = r.take(1)[0] as usize;
            let n = r.take(1)[0] as usize;
            let kinds = r.take(n).to_vec();
            let gate = r.bytes();
            if sim.w.tick != start_tick {
                bad = Some(format!("beat {beats}: start tick {} vs chain {start_tick}", sim.w.tick));
                break;
            }
            let mut records = [[0u8; 2]; 12];
            for s in 0..12 {
                records[s] = [rec[2 * s], rec[2 * s + 1]];
            }
            sim.drops = kinds;
            sim.drop_cut = cut;
            sim.set_records(records);
            sim.run_beat_opts(true, |_, _| {});
            if sim.to_bytes() != gate {
                bad = Some(format!("beat {beats}: World differs at the gate (preview tick {}, hash {:016x})", sim.w.tick, sim.hash()));
            }
            beats += 1;
        }
        match bad {
            None => println!("{f}: preview = chain at the start + {beats} gates; DONE at tick {}, champion slot {}, hash {:016x}", sim.w.tick, sim.w.dir.champion, sim.hash()),
            Some(e) => {
                failed += 1;
                println!("{f}: MISMATCH {e}");
            }
        }
    }
    std::process::exit(if failed == 0 { 0 } else { 1 });
}
