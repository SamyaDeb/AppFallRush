//! Arena W1 CU table (LiteSVM): ticks with agent intents through the program's intent path (`BENCH_STEP` what 7:
//! decode → `w.intents` from the instruction → whole `step()` → encode), one transaction per tick, checked against a
//! native step every tick (World hash). Each map runs an intent arm (a random valid schedule re-drawn every beat) and
//! an AUTO arm on the same seed, so the table shows what intents cost.
//! Rows: the 4 deal maps with 12 players (6 agent seats + 6 bots, the Arena round-1 shape) and the Final with 3 agent
//! seats (the doc 03 §6.5 condition: worst tick ≤ 300k CU).
//! Run (heavy): `scripts/a1-sbf.sh`. Env: `INTENT_SECS` (default 40 s of RUSH per arm), `INTENT_OUT` (report path).

use litesvm::LiteSVM;
use rush_core::bots::intent::{self, BeatMark, Intent};
use rush_core::config::MovementParams;
use rush_core::mapblob::MapView;
use rush_core::world::{self, NoHasher, StepEvents, World, MAX_PLAYERS};
use solana_sdk::account::Account;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::message::Message;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::Transaction;

fn pct(v: &mut [u64], p: f64) -> u64 {
    v.sort_unstable();
    if v.is_empty() {
        return 0;
    }
    v[((v.len() - 1) as f64 * p).round() as usize]
}

/// A League world: `agents` agent seats, then plain bots up to `players`.
fn setup(m: &MapView, players: usize, agents: usize, seed: u64) -> World {
    let mut w = World::new(m, 30);
    w.hazard_seed = seed;
    for s in 0..players {
        if s < agents {
            intent::make_agent_seat(&mut w, m, s);
        } else {
            w.add_player(m, s, true);
        }
    }
    let mut ev = StepEvents::default();
    let target = if players <= 3 { 1 } else { (agents.saturating_sub(1)).max(1) as u8 };
    rush_core::rules::begin_round(&mut w, m, 0, target, ((1u32 << players) - 1) as u16, 0, 0, &mut ev);
    w
}

struct Arm {
    p50: u64,
    p95: u64,
    max: u64,
    ticks: usize,
    beats: u32,
    parity: bool,
}

#[allow(clippy::too_many_arguments)]
fn run_arm(svm: &mut LiteSVM, pid: Pubkey, payer: &Keypair, blob: &[u8], players: usize, agents: usize, seed: u64, intents_on: bool, secs: u32) -> Arm {
    let m = MapView::new(blob).unwrap();
    let mut w = setup(&m, players, agents, seed);
    let map_key = Pubkey::new_unique();
    let world_key = Pubkey::new_unique();
    svm.set_account(map_key, Account { lamports: 1_000_000_000, data: blob.to_vec(), owner: pid, executable: false, rent_epoch: 0 }).unwrap();
    let mut wb = vec![0u8; 4096];
    let n = w.to_bytes(&mut wb);
    wb.truncate(n);
    svm.set_account(world_key, Account { lamports: 1_000_000_000, data: wb, owner: pid, executable: false, rent_epoch: 0 }).unwrap();
    let params = MovementParams::default();
    let mut rng = rush_core::vectors::Rng(seed ^ 0xC0DE);
    let mut ev = StepEvents::default();
    let (mut cus, mut parity, mut beats) = (Vec::new(), true, 0u32);
    let mut mark = BeatMark::at(&w, &m);
    let mut need_beat = true;
    let mut guard = 0;
    while cus.len() < (30 * secs) as usize && !rush_core::rules::is_over(&w) && guard < 30 * (secs + 10) {
        guard += 1;
        if need_beat && w.round.phase == rush_core::rules::phase::RUSH {
            for s in 0..agents {
                let it = if intents_on { intent::random_intent(&w, s, &mut rng) } else { Intent::AUTO };
                intent::set_intent(&mut w, s, it);
            }
            mark = BeatMark::at(&w, &m);
            beats += 1;
            need_beat = false;
        }
        let mut data = vec![0x20u8, 7];
        for s in 0..MAX_PLAYERS {
            data.extend_from_slice(&w.intents[s].to_bytes());
        }
        let ix = Instruction { program_id: pid, accounts: vec![AccountMeta::new_readonly(map_key, false), AccountMeta::new(world_key, false)], data };
        let msg = Message::new(&[ix], Some(&payer.pubkey()));
        let tx = Transaction::new(&[payer], msg, svm.latest_blockhash());
        let meta = svm.send_transaction(tx).unwrap_or_else(|e| panic!("tick {}: {:?} {:?}", w.tick, e.err, e.meta.logs));
        svm.expire_blockhash();
        ev.n = 0;
        world::step(&mut w, &[None; MAX_PLAYERS], &m, &params, &mut NoHasher, &mut ev);
        let chain = svm.get_account(&world_key).unwrap();
        let mut cw = w;
        if !cw.load_from(&chain.data) || cw.hash() != w.hash() {
            parity = false;
        }
        if w.round.phase == rush_core::rules::phase::RUSH {
            cus.push(meta.compute_units_consumed);
            if intent::beat_boundary(&w, &m, &mark) {
                need_beat = true;
            }
        }
    }
    let ticks = cus.len();
    let (p50, p95, max) = (pct(&mut cus.clone(), 0.5), pct(&mut cus.clone(), 0.95), cus.iter().copied().max().unwrap_or(0));
    Arm { p50, p95, max, ticks, beats, parity }
}

#[test]
fn cu_per_tick_with_intents() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let so = root.join("crates/target/deploy/rush_core_sbf_check.so");
    let bytes = std::fs::read(&so).unwrap_or_else(|e| panic!("{}: {e} (run cargo build-sbf first)", so.display()));
    let secs: u32 = std::env::var("INTENT_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let mut cb = solana_compute_budget::compute_budget::ComputeBudget::new_with_defaults(false, false);
    cb.compute_unit_limit = 200_000_000; // measure, don't cap
    let mut svm = LiteSVM::new().with_compute_budget(cb);
    let pid = Pubkey::new_unique();
    svm.add_program(pid, &bytes).unwrap();
    let payer = Keypair::new();
    svm.airdrop(&payer.pubkey(), 1_000_000_000_000).unwrap();
    let mut report = format!(
        "Arena intents CU per tick (LiteSVM 0.9.1, 30 Hz, up to {secs} s of RUSH per arm; CU = decode + intents + whole step + encode, one tx per tick)\n\n\
         | map | players (agents) | arm | ticks | beats | CU p50 | CU p95 | CU max | parity |\n|---|---|---|---|---|---|---|---|---|\n"
    );
    let mut all_ok = true;
    let mut final3_max = 0u64;
    for (stem, players, agents) in [("BlockPartyDash", 12, 6), ("GooTower", 12, 6), ("StarScramble", 12, 6), ("CrumbleShelf", 12, 6), ("CrumbleShelf", 3, 3)] {
        let blob = std::fs::read(root.join(format!("maps/{stem}.mapblob"))).unwrap();
        for on in [false, true] {
            let a = run_arm(&mut svm, pid, &payer, &blob, players, agents, 0xA1 ^ stem.len() as u64, on, secs);
            all_ok &= a.parity;
            if players == 3 && on {
                final3_max = a.max;
            }
            let line = format!("| {stem} | {players} ({agents}) | {} | {} | {} | {} | {} | {} | {} |\n", if on { "intents" } else { "auto" }, a.ticks, a.beats, a.p50, a.p95, a.max, if a.parity { "OK" } else { "MISMATCH" });
            print!("{line}");
            report += &line;
        }
    }
    report += &format!("\nFinal, 3 agent seats with intents: worst tick {final3_max} CU (doc 03 §6.5 bar: ≤ 300,000).\n");
    let out = std::env::var("INTENT_OUT").map(std::path::PathBuf::from).unwrap_or_else(|_| root.join("docs/proof/a1/sbf-intents-cu.md"));
    std::fs::create_dir_all(out.parent().unwrap()).ok();
    std::fs::write(&out, &report).unwrap();
    assert!(all_ok, "sBPF World differs from native with intents");
}
