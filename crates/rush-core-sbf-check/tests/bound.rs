//! C1 hard bound (LiteSVM): every `step_slice(…, SLICE_WORK)` call stays under [`CU_BOUND`] compute units, and its
//! CU is explained by the work meter: `CU ≤ CU_PER_WORK × metered work + CU_FIXED` (meter honesty).
//!
//! Fixtures: the 3 saved stall Worlds (`docs/proof/a3/stall/*.bin`, World at the start of the stalled tick + the
//! beat's 12 intents) and adversarial Worlds built here on BlockPartyDash (the map with the most knock hazards: 2 bars,
//! 6 mallets, 8 balls): all 12 seats agents (tier GOOD) parked on WaitClear points with a look-ahead (the 96-probe
//! `path_clear_ahead`), every intent that shapes those margins / routes, a glance tick for each slot group, several
//! hazard phases. Each fixture runs (a) the tick's real slice chain from `from = 0` and (b) a slice started at every
//! `from` 1..=12 on the tick's start state. Every call is checked against native `step_slice` (same `next`, same World
//! bytes).
//!
//! Run (heavy): `scripts/c1-bound.sh` (cargo build-sbf + this test). Report: `BOUND_OUT` (default
//! `docs/proof/a1/c1/sbf-bound.txt`). `BOUND_PHASES` = hazard phases per adversarial fixture (default 6).

use litesvm::LiteSVM;
use rush_core::bots::intent::Intent;
use rush_core::collide::Scene;
use rush_core::config::MovementParams;
use rush_core::mapblob::MapView;
use rush_core::world::{self, StepEvents, World, MAX_PLAYERS, SLICE_WORK};
use solana_sdk::account::Account;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::message::Message;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::Transaction;

/// The hard bound on one `step_slice(SLICE_WORK)` call (the chain transaction has 1.4M; the gated crank spends ≈ 31k
/// before `step_slice`, the rest is headroom).
const CU_BOUND: u64 = 1_000_000;
/// Meter honesty: compute units per metered work unit (the meter's design price is ≈ 100 CU per unit).
const CU_PER_WORK: u64 = 130;
/// The whole transaction (entry, World decode / encode, the call) must also fit the crank's 1.4M with margin.
const TX_BOUND: u64 = 1_300_000;
/// Meter honesty: the fixed allowance per call. What the meter does not price: the scene pose, director and
/// start / end-of-tick rules (a call that only ends the tick: 72–85k CU at ≈ 0 work) and, per player stepped, the cost
/// beyond `PLAYER_BASE_WORK` (150 work ≈ 19.5k CU at 130: a light player measures ≈ 25–40k). A slice steps players
/// until 1000 work, so ≤ 7 light players + one more; the report prints the worst unmetered CU per players-stepped
/// count. Measured worst over every fixture: 217,213 CU (C1 report); 250,000 keeps ≈ 15 % margin.
const CU_FIXED: u64 = 250_000;

const MAP_FILES: [&str; 5] = ["BlockPartyDash", "GooTower", "StarScramble", "CrumbleShelf", "Lobby"];

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Sha;
impl rush_core::world::Hasher for Sha {
    fn sha256(&mut self, _parts: &[&[u8]]) -> [u8; 32] {
        [0; 32]
    }
}

fn world_bytes(w: &World) -> Vec<u8> {
    let mut b = [0u8; 2048];
    let n = w.to_bytes(&mut b);
    b[..n].to_vec()
}

fn blob_of(w: &World) -> usize {
    let id = if w.round_index >= 1 { w.map_key } else { rush_core::deal::LOBBY };
    if (id as usize) < 4 {
        id as usize
    } else {
        4
    }
}

struct Svm {
    svm: LiteSVM,
    pid: Pubkey,
    payer: Keypair,
    maps: Vec<Pubkey>,
    world: Pubkey,
}

#[derive(Clone, Copy, Debug)]
struct Call {
    next: u8,
    work: u32,
    cu: u64,
    tx_cu: u64,
}

impl Svm {
    fn new(blobs: &[Vec<u8>]) -> Svm {
        let so = root().join("crates/target/deploy/rush_core_sbf_check.so");
        let bytes = std::fs::read(&so).unwrap_or_else(|e| panic!("{}: {e} (run cargo build-sbf first)", so.display()));
        // measure past 1.4M so a failing fixture reports its real cost
        let mut cb = solana_compute_budget::compute_budget::ComputeBudget::new_with_defaults(false, false);
        cb.compute_unit_limit = 50_000_000;
        let mut svm = LiteSVM::new().with_compute_budget(cb);
        let pid = Pubkey::new_unique();
        svm.add_program(pid, &bytes).unwrap();
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 1_000_000_000_000).unwrap();
        let maps: Vec<Pubkey> = blobs
            .iter()
            .map(|b| {
                let k = Pubkey::new_unique();
                svm.set_account(k, Account { lamports: 1_000_000_000, data: b.clone(), owner: pid, executable: false, rent_epoch: 0 }).unwrap();
                k
            })
            .collect();
        Svm { svm, pid, payer, maps, world: Pubkey::new_unique() }
    }

    /// One `step_slice` on sBPF from `bytes`; returns the call and the World bytes after it.
    fn slice(&mut self, map: usize, bytes: &[u8], intents: &[[u8; 2]; 12], from: u8, budget: u16) -> (Call, Vec<u8>) {
        let mut data = bytes.to_vec();
        data.resize(2048, 0);
        self.svm.set_account(self.world, Account { lamports: 1_000_000_000, data, owner: self.pid, executable: false, rent_epoch: 0 }).unwrap();
        let mut d = vec![0x20, 8, from, budget as u8, (budget >> 8) as u8];
        for it in intents {
            d.extend_from_slice(it);
        }
        let ix = Instruction { program_id: self.pid, accounts: vec![AccountMeta::new_readonly(self.maps[map], false), AccountMeta::new(self.world, false)], data: d };
        let tx = Transaction::new(&[&self.payer], Message::new(&[ix], Some(&self.payer.pubkey())), self.svm.latest_blockhash());
        let meta = self.svm.send_transaction(tx).unwrap_or_else(|e| panic!("slice tx failed: {:?}", e.err));
        self.svm.expire_blockhash();
        let r = &meta.return_data.data;
        let call = Call { next: r[0], work: u32::from_le_bytes(r[1..5].try_into().unwrap()), cu: u64::from_le_bytes(r[5..13].try_into().unwrap()), tx_cu: meta.compute_units_consumed };
        let after = self.svm.get_account(&self.world).unwrap().data;
        let w = World::from_bytes(&after).expect("sBPF world");
        (call, world_bytes(&w))
    }
}

/// Native `step_slice` on a copy (the reference for the sBPF call).
fn native(blobs: &[Vec<u8>], bytes: &[u8], intents: &[[u8; 2]; 12], from: u8) -> (u8, u32, Vec<u8>) {
    let (n, wk, b, _) = native_n(blobs, bytes, intents, from);
    (n, wk, b)
}

/// [`native`] and the number of players the call stepped (slots `from..next` that are active and simulated).
fn native_n(blobs: &[Vec<u8>], bytes: &[u8], intents: &[[u8; 2]; 12], from: u8) -> (u8, u32, Vec<u8>, usize) {
    let w0 = World::from_bytes(bytes).unwrap();
    let (n, wk, b) = native_inner(blobs, bytes, intents, from);
    let end = if n == 0 { MAX_PLAYERS } else { n as usize };
    let players = (from as usize..end).filter(|&s| w0.players[s].active() && rush_core::rules::simulates(&w0, s)).count();
    (n, wk, b, players)
}

fn native_inner(blobs: &[Vec<u8>], bytes: &[u8], intents: &[[u8; 2]; 12], from: u8) -> (u8, u32, Vec<u8>) {
    let mut w = Box::new(World::from_bytes(bytes).unwrap());
    for s in 0..MAX_PLAYERS {
        w.intents[s] = Intent::from_bytes(intents[s]);
    }
    let v = MapView::new(&blobs[blob_of(&w)]).unwrap();
    let mut sc = Scene::new(v);
    let mut ev = StepEvents::default();
    let next = world::step_slice(&mut w, &[None; MAX_PLAYERS], &v, &MovementParams::default(), &mut Sha, &mut ev, &mut sc, from, SLICE_WORK);
    (next, sc.work.get(), world_bytes(&w))
}

/// The tick's start state as a slice with `from > 0` sees it: tick + 1, director and start-of-tick rules applied.
fn tick_started(blobs: &[Vec<u8>], bytes: &[u8]) -> Vec<u8> {
    let mut w = Box::new(World::from_bytes(bytes).unwrap());
    let v = MapView::new(&blobs[blob_of(&w)]).unwrap();
    let mut ev = StepEvents::default();
    w.tick += 1;
    let tick = w.tick;
    rush_core::rules::director::before_tick(&mut w, &v, tick, &mut Sha, &mut ev);
    rush_core::rules::begin_tick(&mut w, &v, tick, &mut ev);
    world_bytes(&w)
}

struct Fixture {
    name: String,
    bytes: Vec<u8>,
    intents: [[u8; 2]; 12],
    /// `None`: the tick's chain from 0 and every from 1..=12 on its start state; `Some(k)`: only the slice from `k` on
    /// `bytes` (a state saved mid-tick by the scan).
    from: Option<u8>,
}

fn stall_fixtures() -> Vec<Fixture> {
    let dir = root().join("docs/proof/a3/stall");
    let mut v: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "bin")).collect();
    v.sort();
    v.iter()
        .map(|p| {
            let f = std::fs::read(p).unwrap();
            let (bytes, it) = f.split_at(f.len() - 24);
            let intents: [[u8; 2]; 12] = core::array::from_fn(|s| [it[2 * s], it[2 * s + 1]]);
            Fixture { name: p.file_stem().unwrap().to_string_lossy().into_owned(), bytes: bytes.to_vec(), intents, from: None }
        })
        .collect()
}

#[derive(Default)]
struct Stats {
    calls: u64,
    max_cu: u64,
    max_at: String,
    max_tx: u64,
    /// max over calls of CU − CU_PER_WORK × work (the fixed part the meter does not explain)
    max_unmetered: i64,
    max_ratio_x100: u64,
    /// worst CU − CU_PER_WORK·work by players stepped in the call
    by_players: [i64; 13],
    fails: Vec<String>,
}

impl Stats {
    fn add_n(&mut self, at: &str, c: &Call, players: usize) {
        let un = c.cu as i64 - (CU_PER_WORK * c.work as u64) as i64;
        let k = players.min(12);
        self.by_players[k] = self.by_players[k].max(un);
        self.add(at, c);
    }

    fn add(&mut self, at: &str, c: &Call) {
        self.calls += 1;
        if c.cu > self.max_cu {
            self.max_cu = c.cu;
            self.max_at = format!("{at} work {}", c.work);
        }
        self.max_tx = self.max_tx.max(c.tx_cu);
        let un = c.cu as i64 - (CU_PER_WORK * c.work as u64) as i64;
        self.max_unmetered = self.max_unmetered.max(un);
        if c.work > 0 {
            self.max_ratio_x100 = self.max_ratio_x100.max(c.cu * 100 / c.work as u64);
        }
        if c.tx_cu > TX_BOUND {
            self.fails.push(format!("{at}: transaction {} CU > {TX_BOUND}", c.tx_cu));
        }
        if c.cu > CU_BOUND {
            self.fails.push(format!("{at}: {} CU > bound {CU_BOUND}", c.cu));
        }
        if c.cu > CU_PER_WORK * c.work as u64 + CU_FIXED {
            self.fails.push(format!("{at}: {} CU > {CU_PER_WORK} × {} work + {CU_FIXED} (meter honesty)", c.cu, c.work));
        }
    }
}

fn run_fixture(svm: &mut Svm, blobs: &[Vec<u8>], fx: &Fixture, st: &mut Stats, report: &mut String) {
    let map = blob_of(&World::from_bytes(&fx.bytes).unwrap());
    if let Some(k) = fx.from {
        let (n_next, _, n_bytes, np) = native_n(blobs, &fx.bytes, &fx.intents, k);
        let (c, s_bytes) = svm.slice(map, &fx.bytes, &fx.intents, k, SLICE_WORK as u16);
        assert_eq!((c.next, &s_bytes), (n_next, &n_bytes), "{} from {k}: sBPF ≠ native", fx.name);
        st.add_n(&format!("{} from {k}", fx.name), &c, np);
        report.push_str(&format!("{}: from {k}→{}: {} CU / {} work\n", fx.name, c.next, c.cu, c.work));
        return;
    }
    let mut line = format!("{}: chain", fx.name);
    let mut fmax = 0u64;
    // (a) the tick's real slice chain
    let mut bytes = fx.bytes.clone();
    let mut from = 0u8;
    for k in 0..64 {
        let (n_next, _, n_bytes, np) = native_n(blobs, &bytes, &fx.intents, from);
        let (c, s_bytes) = svm.slice(map, &bytes, &fx.intents, from, SLICE_WORK as u16);
        assert_eq!((c.next, &s_bytes), (n_next, &n_bytes), "{} slice {k} from {from}: sBPF ≠ native", fx.name);
        st.add_n(&format!("{} chain from {from}", fx.name), &c, np);
        fmax = fmax.max(c.cu);
        line += &format!(" {from}→{}:{}k/{}w", c.next, c.cu / 1000, c.work);
        bytes = s_bytes;
        from = c.next;
        if from == 0 {
            break;
        }
    }
    // (b) a slice started at every from on the tick's start state
    let started = tick_started(blobs, &fx.bytes);
    line += " | from k:";
    for k in 1..=MAX_PLAYERS as u8 {
        let (n_next, _, n_bytes, np) = native_n(blobs, &started, &fx.intents, k);
        let (c, s_bytes) = svm.slice(map, &started, &fx.intents, k, SLICE_WORK as u16);
        assert_eq!((c.next, &s_bytes), (n_next, &n_bytes), "{} from {k}: sBPF ≠ native", fx.name);
        st.add_n(&format!("{} from {k}", fx.name), &c, np);
        fmax = fmax.max(c.cu);
        line += &format!(" {k}:{}k", c.cu / 1000);
    }
    report.push_str(&format!("{line} | max {fmax}\n"));
}

/// Diagnostic (env-gated, not part of the bound): `BOUND_TRACE=<fixture stem>:<from>` runs only that slice (from the
/// tick's start state), e.g. under `SBF_TRACE_DIR` for `tools/p2/sbf-prof.py`.
#[test]
fn trace_one_slice() {
    let Ok(spec) = std::env::var("BOUND_TRACE") else { return };
    let (name, from) = spec.split_once(':').unwrap();
    let from: u8 = from.parse().unwrap();
    let blobs: Vec<Vec<u8>> = MAP_FILES.iter().map(|f| std::fs::read(root().join(format!("maps/{f}.mapblob"))).unwrap()).collect();
    let mut svm = Svm::new(&blobs);
    let fx = stall_fixtures().into_iter().find(|f| f.name == name).expect("fixture");
    let map = blob_of(&World::from_bytes(&fx.bytes).unwrap());
    let started = if from == 0 { fx.bytes.clone() } else { tick_started(&blobs, &fx.bytes) };
    let (c, _) = svm.slice(map, &started, &fx.intents, from, SLICE_WORK as u16);
    println!("{name} from {from}: {c:?}");
}

#[test]
fn step_slice_cu_is_bounded() {
    if std::env::var("BOUND_TRACE").is_ok() {
        return;
    }
    let blobs: Vec<Vec<u8>> = MAP_FILES.iter().map(|f| std::fs::read(root().join(format!("maps/{f}.mapblob"))).unwrap()).collect();
    let mut svm = Svm::new(&blobs);
    let mut report = String::new();
    let mut groups: Vec<(&str, Vec<Fixture>)> = vec![("stall Worlds (docs/proof/a3/stall)", stall_fixtures())];
    if std::env::var("BOUND_ONLY_STALL").is_err() {
        groups.push(("adversarial (BlockPartyDash, WaitClear look-aheads)", rush_core_sbf_check_fixtures::adversarial(&blobs)));
    }
    let mut all = Stats::default();
    for (gname, fxs) in &groups {
        let mut st = Stats::default();
        report.push_str(&format!("== {gname}: {} fixtures\n", fxs.len()));
        for fx in fxs {
            run_fixture(&mut svm, &blobs, fx, &mut st, &mut report);
        }
        assert!(st.calls > 0, "{gname}: no step_slice call ran (fixtures missing?)");
        report.push_str(&format!(
            "   {} calls, max CU {} ({}), headroom to {CU_BOUND}: {}; max tx CU {}; max CU − {CU_PER_WORK}·work {}; max CU/work {}.{:02}\n",
            st.calls,
            st.max_cu,
            st.max_at,
            CU_BOUND as i64 - st.max_cu as i64,
            st.max_tx,
            st.max_unmetered,
            st.max_ratio_x100 / 100,
            st.max_ratio_x100 % 100
        ));
        all.calls += st.calls;
        all.max_tx = all.max_tx.max(st.max_tx);
        if st.max_cu > all.max_cu {
            all.max_cu = st.max_cu;
            all.max_at = st.max_at.clone();
        }
        all.max_unmetered = all.max_unmetered.max(st.max_unmetered);
        for k in 0..13 {
            all.by_players[k] = all.by_players[k].max(st.by_players[k]);
        }
        all.max_ratio_x100 = all.max_ratio_x100.max(st.max_ratio_x100);
        all.fails.extend(st.fails);
    }
    report.push_str(&format!(
        "ALL: {} calls, max CU {} ({}), bound {CU_BOUND}, headroom {}; max tx CU {} (bound {TX_BOUND}); meter honesty CU ≤ {CU_PER_WORK}·work + {CU_FIXED}: max CU − {CU_PER_WORK}·work = {}; failures {}\n",
        all.calls,
        all.max_cu,
        all.max_at,
        CU_BOUND as i64 - all.max_cu as i64,
        all.max_tx,
        all.max_unmetered,
        all.fails.len()
    ));
    report.push_str(&format!("worst CU − {CU_PER_WORK}·work by players stepped in the call (0 = end of tick only):"));
    for (k, v) in all.by_players.iter().enumerate() {
        if *v != 0 {
            report.push_str(&format!(" {k}:{v}"));
        }
    }
    report.push('\n');
    for f in all.fails.iter().take(40) {
        report.push_str(&format!("FAIL {f}\n"));
    }
    print!("{report}");
    let out = std::env::var("BOUND_OUT").map(std::path::PathBuf::from).unwrap_or_else(|_| root().join("docs/proof/a1/c1/sbf-bound.txt"));
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    std::fs::write(&out, &report).unwrap();
    assert!(all.fails.is_empty(), "{} calls over the bound / meter honesty", all.fails.len());
}

/// The adversarial fixtures (kept in a module so the generator reads as one unit).
mod rush_core_sbf_check_fixtures {
    use super::*;
    use rush_core::motor::flag;

    /// (code, arg) records that shape the WaitClear margins or the route choice (Race), plus AUTO.
    const RACE_INTENTS: [[u8; 2]; 7] = [[4, 255], [5, 255], [1, 0], [1, 1], [1, 2], [1, 3], [0, 255]];

    pub fn adversarial(blobs: &[Vec<u8>]) -> Vec<Fixture> {
        let mut v = Vec::new();
        clones(&mut v);
        parked(blobs, &mut v);
        scan(blobs, &mut v);
        v
    }

    /// Every seat a copy of the stall's heavy seat (same spot, same route state, the same or another shaping
    /// intent), at three consecutive ticks so each slot group's WaitClear glance (every 3 ticks, slot-staggered)
    /// falls on the tick.
    fn clones(v: &mut Vec<Fixture>) {
        for st in stall_fixtures() {
            let w0 = World::from_bytes(&st.bytes).unwrap();
            let heavy = match st.name.as_str() {
                "stall-1408" => 2,
                _ => 5,
            };
            for shift in 0..3u32 {
                for (k, it) in RACE_INTENTS.iter().enumerate().take(5) {
                    let mut w = w0;
                    for s in 0..MAX_PLAYERS {
                        if s != heavy {
                            w.players[s] = w0.players[heavy];
                        }
                    }
                    w.tick += shift;
                    v.push(Fixture { name: format!("clone-{}-t+{shift}-i{k}", st.name), bytes: world_bytes(&w), intents: [*it; 12], from: None });
                }
            }
        }
    }

    /// Bots parked on every WaitClear point with a look-ahead (`arg ≥ 1`) of BlockPartyDash, 12 per fixture
    /// (route, waypoint, section and checkpoint set so the next tick glances from there), three glance ticks, several
    /// hazard phases (the round start moved), the shaping intents.
    fn parked(_blobs: &[Vec<u8>], v: &mut Vec<Fixture>) {
        let phases: usize = std::env::var("BOUND_PHASES").ok().and_then(|x| x.parse().ok()).unwrap_or(6);
        let st = stall_fixtures().into_iter().find(|f| f.name == "stall-1249").unwrap();
        let w0 = World::from_bytes(&st.bytes).unwrap();
        let blob = std::fs::read(root().join("maps/BlockPartyDash.mapblob")).unwrap();
        let m = MapView::new(&blob).unwrap();
        // (route, waypoint, section, x, y, z) of every WaitClear-with-look-ahead point, from the BOT_ROUTES words
        let mut pts = Vec::new();
        let n = m.bot_word(0).max(0) as usize;
        let mut o = 1;
        for r in 0..n {
            let sec = m.bot_word(o);
            let np = m.bot_word(o + 1).max(0) as usize;
            for k in 0..np {
                let b = o + 2 + k * 6;
                if m.bot_word(b + 4) == 2 && m.bot_word(b + 5) > 0 {
                    pts.push((r as u8, k as u8, sec, m.bot_word(b), m.bot_word(b + 1), m.bot_word(b + 2)));
                }
            }
            o += 2 + np * 6;
        }
        assert!(!pts.is_empty());
        let groups = pts.len().div_ceil(MAX_PLAYERS);
        for g in 0..groups {
            for ph in 0..phases {
                for shift in 0..3u32 {
                    let mut w = w0;
                    for s in 0..MAX_PLAYERS {
                        let (r, k, sec, x, y, z) = pts[(g * MAX_PLAYERS + s) % pts.len()];
                        let p = &mut w.players[s];
                        p.m.pos = rush_core::vec::IVec3::new(x, y, z);
                        p.m.vel = rush_core::vec::IVec3::ZERO;
                        p.m.flags = (p.m.flags & flag::BOT) | flag::GROUNDED;
                        p.m.stun = 0;
                        p.m.immunity = 0;
                        p.m.surface = 0;
                        p.m.land = 0;
                        p.bot.route = r;
                        p.bot.wp = k;
                        p.bot.section = sec.clamp(0, 255) as u8;
                        p.bot.flags |= rush_core::bots::bf::NAV_LIVE | rush_core::bots::bf::INIT;
                        p.bot.flags &= !(rush_core::bots::bf::WAS_STUNNED | rush_core::bots::bf::WAS_RESPAWNING);
                        p.bot.aux_tick = 0;
                        p.r.checkpoint = sec.clamp(0, 255) as u8;
                    }
                    w.round_start = w.round_start.wrapping_sub(ph as u32 * 37);
                    w.tick += shift;
                    let it = RACE_INTENTS[(g + ph) % RACE_INTENTS.len()];
                    v.push(Fixture { name: format!("parked-g{g}-p{ph}-t+{shift}"), bytes: world_bytes(&w), intents: [it; 12], from: None });
                }
            }
        }
    }

    /// The heaviest slices of native League matches (random intents re-drawn every beat, all 4 rounds): every slice
    /// timed natively (min of 3 re-runs), the top `BOUND_SCAN_TOP` (default 6) per map kept with their mid-tick state.
    fn scan(blobs: &[Vec<u8>], v: &mut Vec<Fixture>) {
        use rush_core::bots::intent::{self, BeatMark};
        let seeds: u64 = std::env::var("BOUND_SCAN").ok().and_then(|x| x.parse().ok()).unwrap_or(4);
        let top: usize = std::env::var("BOUND_SCAN_TOP").ok().and_then(|x| x.parse().ok()).unwrap_or(6);
        let params = MovementParams::default();
        let mut best: Vec<Vec<(u128, Fixture)>> = (0..5).map(|_| Vec::new()).collect();
        for seed in 1..=seeds {
            let lv = MapView::new(&blobs[4]).unwrap();
            let mut w = Box::new(World::new(&lv, 30));
            w.reset(&lv, 30);
            let mut s32 = [0u8; 32];
            s32[..8].copy_from_slice(&(seed * 7919).to_le_bytes());
            let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
            let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
            let rh = rush_core::transcript::roster_hash(&mut Sha, &e);
            rush_core::rules::director::start_match(&mut w, &lv, &s32, 12, &rh, &mut Sha);
            let mask: u16 = if seed % 2 == 1 { 0xFFF } else { 0x03F };
            for s in 0..12 {
                if mask >> s & 1 == 1 {
                    w.players[s].bot.tier = rush_core::bots::tier::GOOD;
                }
            }
            intent::set_league(&mut w, mask);
            let mut rng = rush_core::vectors::Rng(seed ^ 0xB0D);
            let mut mark: Option<BeatMark> = None;
            for _ in 0..30 * 1500 {
                if let Some(id) = rush_core::rules::director::needs_map(&w) {
                    let k = if (id as usize) < 4 { id as usize } else { 4 };
                    rush_core::rules::director::load_round(&mut w, &MapView::new(&blobs[k]).unwrap(), &mut Sha);
                }
                let bi = blob_of(&w);
                let vm = MapView::new(&blobs[bi]).unwrap();
                if w.round.phase == rush_core::rules::phase::RUSH {
                    if mark.as_ref().is_none_or(|m| intent::beat_boundary(&w, &vm, m)) {
                        for s in 0..12 {
                            if mask >> s & 1 == 1 {
                                let it = intent::random_intent(&w, s, &mut rng);
                                intent::set_intent(&mut w, s, it);
                            }
                        }
                        mark = Some(BeatMark::at(&w, &vm));
                    }
                } else {
                    mark = None;
                }
                let intents: [[u8; 2]; 12] = core::array::from_fn(|s| w.intents[s].to_bytes());
                let mut from = 0u8;
                loop {
                    let before = world_bytes(&w);
                    let mut sc = Scene::new(vm);
                    let mut ev = StepEvents::default();
                    let c = std::time::Instant::now();
                    let next = world::step_slice(&mut w, &[None; MAX_PLAYERS], &vm, &params, &mut Sha, &mut ev, &mut sc, from, SLICE_WORK);
                    let mut us = c.elapsed().as_nanos();
                    let floor = best[bi].iter().map(|x| x.0).min().unwrap_or(0);
                    if best[bi].len() < top || us > floor {
                        for _ in 0..3 {
                            let (_, _, _) = (0, 0, 0);
                            let c = std::time::Instant::now();
                            let _ = native(blobs, &before, &intents, from);
                            us = us.min(c.elapsed().as_nanos());
                        }
                        if best[bi].len() < top || us > floor {
                            best[bi].push((us, Fixture { name: format!("scan-s{seed}-{}-t{}-f{from}", MAP_FILES[bi], w.tick), bytes: before, intents, from: Some(from) }));
                            best[bi].sort_by(|a, b| b.0.cmp(&a.0));
                            best[bi].truncate(top);
                        }
                    }
                    from = next;
                    if from == 0 {
                        break;
                    }
                }
                if w.dir.phase >= rush_core::rules::director::phase::DONE {
                    break;
                }
            }
        }
        for b in best {
            for (_, f) in b {
                v.push(f);
            }
        }
    }
}
