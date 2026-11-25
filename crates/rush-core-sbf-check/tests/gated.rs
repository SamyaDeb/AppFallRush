//! Arena W3 gated mode on the real `fall_rush_arena.so` (LiteSVM 0.9.1), interface `docs/arena/interfaces/
//! program-gated.md` v1. The arena is built through the program's own instructions (init_arena, init_input,
//! set_arena, open_lobby, set_gate, join_agent, start_sim); map blobs are the repo's real `maps/*.mapblob`, written as
//! sealed blob accounts; the Match is created with `create_match` and set to Dealt (VRF seed) by raw patch.
//! Build first (heavy): `scripts/w3-sbf.sh` (feature `arena`, `programs/target/deploy/fall_rush_arena.so`).
//! Run: `cargo test --offline --release -p rush-core-sbf-check --test gated -- --nocapture --test-threads 1`.

use litesvm::LiteSVM;
use rush_core::mapblob::MapView;
use rush_core::world::World;
use solana_sdk::account::Account;
use solana_sdk::hash::hashv;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::message::Message;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::Transaction;

pub const PID: Pubkey = Pubkey::from_str_const("7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4");
const SYS: Pubkey = Pubkey::from_str_const("11111111111111111111111111111111");
const ARENA_ID: u8 = 3;
const MAP_FILES: [&str; 5] = ["BlockPartyDash", "GooTower", "StarScramble", "CrumbleShelf", "Lobby"];

// Interface v1 §2 account offsets
const GATE: usize = 1432;
const G_MODE: usize = GATE;
const G_REACHED: usize = GATE + 1;
const G_AGENTS: usize = GATE + 2;
const G_BEAT: usize = GATE + 4;
const G_GATE_TICK: usize = GATE + 8;
const G_WINDOW: usize = GATE + 12;
const G_DEADLINE: usize = GATE + 16;
const G_ELIG: usize = GATE + 28;
const G_INTENTS: usize = GATE + 36;
const ARENA_LEN: usize = 1624;
const INPUT_LEN: usize = 568;
// WorldAcc
const W_TICK: usize = 128;
const W_LEN: usize = 132;
const W_PART: usize = 136;
const W_LAST_CODE: usize = 141;
const W_CORE: usize = 142;
const W_WORLD: usize = 208;
// Match (borsh, discriminator included)
const M_STATUS: usize = 26;
const M_VRF: usize = 170;
const ST_DEALT: u8 = 2;

fn d8(pre: &str, name: &str) -> [u8; 8] {
    hashv(&[format!("{pre}:{name}").as_bytes()]).to_bytes()[..8].try_into().unwrap()
}
fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &PID).0
}
fn w(k: Pubkey) -> AccountMeta {
    AccountMeta::new(k, false)
}
fn ro(k: Pubkey) -> AccountMeta {
    AccountMeta::new_readonly(k, false)
}
fn u16at(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(d[o..o + 2].try_into().unwrap())
}
fn u32at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}
fn u64at(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}
fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub struct T {
    pub svm: LiteSVM,
    pub auth: Keypair,
    pub config: Pubkey,
    pub arena: Pubkey,
    pub world: Pubkey,
    pub evlog: Pubkey,
    pub inputs: [Pubkey; 12],
    pub maps: [Pubkey; 5],
    pub blobs: Vec<Vec<u8>>,
    pub m: Pubkey,
}

impl T {
    pub fn new() -> T {
        // every transaction gets the keeper's 1.4M CU (the crank bar: ≤ 1.4M at every budget used)
        let mut cb = solana_compute_budget::compute_budget::ComputeBudget::new_with_defaults(false, false);
        cb.compute_unit_limit = 1_400_000;
        let mut svm = LiteSVM::new().with_compute_budget(cb);
        svm.add_program(PID, &std::fs::read(root().join("programs/target/deploy/fall_rush_arena.so")).expect("scripts/w3-sbf.sh first")).unwrap();
        let auth = Keypair::new();
        svm.airdrop(&auth.pubkey(), 100_000_000_000).unwrap();
        // GameConfig (initialize_config needs an upgradeable program; written directly, as tests/econ.rs)
        let config = pda(&[b"config"]);
        let mut cfg = d8("account", "GameConfig").to_vec();
        cfg.push(1);
        cfg.push(Pubkey::find_program_address(&[b"config"], &PID).1);
        cfg.extend_from_slice(auth.pubkey().as_ref());
        cfg.extend_from_slice(auth.pubkey().as_ref());
        cfg.extend_from_slice(&1u16.to_le_bytes());
        cfg.extend_from_slice(&[1u8; 32]);
        cfg.extend_from_slice(&1u16.to_le_bytes());
        cfg.extend_from_slice(&[2u8; 32]);
        cfg.push(0);
        cfg.extend_from_slice(&0u64.to_le_bytes());
        svm.set_account(config, Account { lamports: 10_000_000, data: cfg, owner: PID, executable: false, rent_epoch: 0 }).unwrap();
        let arena = pda(&[b"arena", &[ARENA_ID]]);
        let world = pda(&[b"world", arena.as_ref()]);
        let evlog = pda(&[b"ev", arena.as_ref()]);
        let inputs: [Pubkey; 12] = core::array::from_fn(|s| pda(&[b"in", arena.as_ref(), &[s as u8]]));
        let mut blobs = Vec::new();
        let maps: [Pubkey; 5] = core::array::from_fn(|_| Pubkey::new_unique());
        for (k, f) in MAP_FILES.iter().enumerate() {
            let body = std::fs::read(root().join(format!("maps/{f}.mapblob"))).unwrap();
            let mut d = vec![0u8; 80];
            d[..8].copy_from_slice(b"FRMAPBLB");
            d[8..40].copy_from_slice(auth.pubkey().as_ref());
            d[40..44].copy_from_slice(&(body.len() as u32).to_le_bytes());
            d[44] = 1;
            d[45] = if k < 4 { k as u8 } else { 254 };
            d.extend_from_slice(&body);
            svm.set_account(maps[k], Account { lamports: 100_000_000, data: d, owner: PID, executable: false, rent_epoch: 0 }).unwrap();
            blobs.push(body);
        }
        let mut t = T { svm, auth, config, arena, world, evlog, inputs, maps, blobs, m: Pubkey::default() };
        let mut data = d8("global", "init_arena").to_vec();
        data.extend_from_slice(&[ARENA_ID, 1]);
        t.auth_ix(data, vec![w(t.auth.pubkey()), ro(config), w(arena), w(world), w(evlog), ro(SYS)]).unwrap();
        for s in 0..12u8 {
            let mut data = d8("global", "init_input").to_vec();
            data.extend_from_slice(&[ARENA_ID, s]);
            t.auth_ix(data, vec![w(t.auth.pubkey()), ro(config), w(arena), w(t.inputs[s as usize]), ro(SYS)]).unwrap();
        }
        let mut data = d8("global", "set_arena").to_vec();
        for k in &t.maps {
            data.extend_from_slice(k.as_ref());
        }
        data.extend_from_slice(&[1, 10]); // parts 1, slot_ms 10 (devnet-as)
        t.auth_ix(data, vec![ro(t.auth.pubkey()), ro(config), w(arena)]).unwrap();
        t
    }

    pub fn send(&mut self, ixs: &[Instruction], signers: &[&Keypair]) -> Result<(u64, Vec<String>), String> {
        let tx = Transaction::new(signers, Message::new(ixs, Some(&signers[0].pubkey())), self.svm.latest_blockhash());
        let r = self.svm.send_transaction(tx).map(|m| (m.compute_units_consumed, m.logs)).map_err(|e| format!("{:?} {}", e.err, e.meta.logs.join(" | ").chars().rev().take(300).collect::<String>().chars().rev().collect::<String>()));
        self.svm.expire_blockhash();
        r
    }

    /// A signed-by-authority instruction (the first meta is the authority).
    pub fn auth_ix(&mut self, data: Vec<u8>, metas: Vec<AccountMeta>) -> Result<(u64, Vec<String>), String> {
        let mut metas = metas;
        metas[0] = AccountMeta { pubkey: self.auth.pubkey(), is_signer: true, is_writable: metas[0].is_writable };
        let a = self.auth.insecure_clone();
        self.send(&[Instruction { program_id: PID, accounts: metas, data }], &[&a])
    }

    /// A new Dealt match (VRF seed `seed`), the lobby opened for it.
    pub fn new_match(&mut self, seed: [u8; 32]) {
        let id: [u8; 16] = Pubkey::new_unique().to_bytes()[..16].try_into().unwrap();
        let mut data = d8("global", "create_match").to_vec();
        data.extend_from_slice(&id);
        data.extend_from_slice(&[7u8; 32]);
        data.push(12);
        let m = pda(&[b"match", &id]);
        let auth = self.auth.pubkey();
        self.auth_ix(data, vec![w(auth), w(self.config), w(m), ro(SYS)]).unwrap();
        let mut a = self.svm.get_account(&m).unwrap();
        a.data[M_STATUS] = ST_DEALT;
        a.data[M_VRF..M_VRF + 32].copy_from_slice(&seed);
        self.svm.set_account(m, a).unwrap();
        self.m = m;
        let mut data = d8("global", "open_lobby").to_vec();
        data.extend_from_slice(m.as_ref());
        let mut metas = vec![ro(auth), w(self.arena), ro(self.world)];
        metas.extend(self.inputs.iter().map(|k| w(*k)));
        self.auth_ix(data, metas).unwrap();
    }

    pub fn set_gate(&mut self, gate_mode: u8, window_ms: u32) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "set_gate").to_vec();
        data.push(gate_mode);
        data.extend_from_slice(&window_ms.to_le_bytes());
        let auth = self.auth.pubkey();
        self.auth_ix(data, vec![ro(auth), w(self.arena)])
    }

    pub fn join_agent(&mut self, slot: u8, seat: &Pubkey) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "join_agent").to_vec();
        data.push(slot);
        data.extend_from_slice(seat.as_ref());
        let auth = self.auth.pubkey();
        // optional session_token = None (the program id)
        self.auth_ix(data, vec![ro(auth), w(self.arena), w(self.inputs[slot as usize]), ro(*seat), ro(PID)])
    }

    pub fn start_sim(&mut self) -> Result<(u64, Vec<String>), String> {
        let auth = self.auth.pubkey();
        self.auth_ix(d8("global", "start_sim").to_vec(), vec![ro(auth), w(self.arena), w(self.world), w(self.m), ro(self.maps[4])])
    }

    pub fn tick_metas(&self, arena_writable: bool) -> Vec<AccountMeta> {
        let mut v = vec![if arena_writable { w(self.arena) } else { ro(self.arena) }, w(self.world), w(self.evlog), w(self.m)];
        v.extend(self.maps.iter().map(|k| ro(*k)));
        v.extend(self.inputs.iter().map(|k| ro(*k)));
        v
    }

    pub fn crank(&mut self, budget: u32, arena_writable: bool) -> (u64, Vec<String>) {
        let mut data = d8("global", "crank").to_vec();
        data.extend_from_slice(&budget.to_le_bytes());
        let ix = Instruction { program_id: PID, accounts: self.tick_metas(arena_writable), data };
        let a = self.auth.insecure_clone();
        self.send(&[ix], &[&a]).expect("crank never fails")
    }

    pub fn arena_data(&self) -> Vec<u8> {
        self.svm.get_account(&self.arena).unwrap().data
    }
    pub fn world_data(&self) -> Vec<u8> {
        self.svm.get_account(&self.world).unwrap().data
    }
    pub fn world(&self) -> World {
        let d = self.world_data();
        let n = u32at(&d, W_LEN) as usize;
        World::from_bytes(&d[W_WORLD..W_WORLD + n]).expect("World decodes")
    }
    /// A gated arena with agent seats `mask` (seat keys returned), started.
    pub fn gated(seed: u8, mask: u16) -> (T, Vec<Keypair>) {
        let mut t = T::new();
        t.new_match([seed; 32]);
        t.set_gate(1, 0).unwrap();
        let mut seats = Vec::new();
        for s in 0..12u8 {
            let k = Keypair::new();
            if mask >> s & 1 == 1 {
                t.svm.airdrop(&k.pubkey(), 1_000_000_000).unwrap();
                t.join_agent(s, &k.pubkey()).unwrap();
            }
            seats.push(k);
        }
        t.start_sim().unwrap();
        (t, seats)
    }
}

fn lobby_world(t: &T) -> World {
    let v = MapView::new(&t.blobs[4]).unwrap();
    World::new(&v, 30)
}

#[test]
fn account_sizes_and_core_version() {
    let (t, _) = T::gated(1, 0x3F);
    assert_eq!(t.arena_data().len(), ARENA_LEN);
    assert_eq!(t.svm.get_account(&t.inputs[0]).unwrap().data.len(), INPUT_LEN);
    assert_eq!(u16at(&t.world_data(), W_CORE), 3, "WorldAcc.core_version = rush_core::VERSION");
    let _ = lobby_world(&t);
}

#[test]
fn gated_start_pauses_the_world_at_beat_0() {
    let (mut t, _) = T::gated(2, 0x3F);
    let a = t.arena_data();
    assert_eq!(a[G_MODE], 1);
    assert_eq!(a[G_REACHED], 1);
    assert_eq!(u16at(&a, G_AGENTS), 0x3F);
    assert_eq!(u32at(&a, G_BEAT), 0);
    assert_eq!(u32at(&a, G_WINDOW), 1000, "10 s at 10 ms slots");
    let now = t.svm.get_sysvar::<solana_sdk::clock::Clock>().slot;
    assert_eq!(u64at(&a, G_DEADLINE), now + 1000);
    assert_eq!(u16at(&a, G_ELIG), 0x3F);
    for s in 0..12 {
        assert_eq!(&a[G_INTENTS + 2 * s..G_INTENTS + 2 * s + 2], &[0, 0xFF], "AUTO");
    }
    // the World: agent seats are bots at tier GOOD with sf::AGENT; League targets set
    let wd = t.world();
    assert_eq!(u32at(&a, G_GATE_TICK), wd.tick);
    for s in 0..12 {
        let p = &wd.players[s];
        assert!(p.active() && p.is_bot());
        assert_eq!(p.r.has(rush_core::rules::sf::AGENT), s < 6, "slot {s}");
        if s < 6 {
            assert_eq!(p.bot.tier, rush_core::bots::tier::GOOD);
        }
    }
    assert_eq!(wd.dir.targets, rush_core::bots::intent::league_targets(6));
    // a gated crank at the gate is a no-op: World bytes and tick unchanged, code GATED (5)
    let before = t.world_data();
    for b in [1000u32, 6000] {
        let (cu, _) = t.crank(b, true);
        let after = t.world_data();
        assert_eq!(&after[W_WORLD..], &before[W_WORLD..], "World bytes unchanged");
        assert_eq!(u32at(&after, W_TICK), u32at(&before, W_TICK));
        assert_eq!(after[W_PART], 0);
        assert_eq!(after[W_LAST_CODE], 5, "tick_code GATED");
        println!("gated no-op crank({b}): {cu} CU");
    }
    // read-only arena in gated mode: BAD_ACCOUNTS no-op
    t.crank(6000, false);
    assert_eq!(t.world_data()[W_LAST_CODE], 3);
    assert_eq!(&t.world_data()[W_WORLD..], &before[W_WORLD..]);
}

#[test]
fn realtime_mode_in_the_arena_build_still_ticks() {
    let mut t = T::new();
    t.new_match([3; 32]);
    t.start_sim().unwrap();
    let t0 = u32at(&t.world_data(), W_TICK);
    let (cu, _) = t.crank(6000, false);
    let d = t.world_data();
    assert_eq!(d[W_LAST_CODE], 0, "RAN");
    assert!(u32at(&d, W_TICK) == t0 + 1 || d[W_PART] != 0, "the World moved");
    assert_eq!(t.arena_data()[G_MODE], 0);
    println!("realtime crank(6000) in the arena build: {cu} CU");
}

#[test]
fn seat_rules() {
    let mut t = T::new();
    t.new_match([4; 32]);
    let seat = Keypair::new();
    // join_agent needs gated mode
    let e = t.join_agent(0, &seat.pubkey()).unwrap_err();
    assert!(e.contains("Custom(6100)"), "{e}");
    t.set_gate(1, 0).unwrap();
    assert!(t.set_gate(2, 0).unwrap_err().contains("Custom(6113)"));
    t.join_agent(0, &seat.pubkey()).unwrap();
    // the same slot twice, the same seat key twice
    assert!(t.join_agent(0, &Keypair::new().pubkey()).unwrap_err().contains("Custom(6102)"));
    assert!(t.join_agent(1, &seat.pubkey()).is_err());
    // a human cannot take an agent seat (SlotTaken)
    let human = Keypair::new();
    t.svm.airdrop(&human.pubkey(), 1_000_000_000).unwrap();
    let mut data = d8("global", "join_lobby").to_vec();
    data.extend_from_slice(&[0, 0]);
    data.extend_from_slice(human.pubkey().as_ref());
    let ix = Instruction { program_id: PID, accounts: vec![AccountMeta::new_readonly(human.pubkey(), true), w(t.arena), w(t.inputs[0]), ro(PID)], data };
    let e = t.send(&[ix], &[&human]).unwrap_err();
    assert!(e.contains("Custom(6023)"), "SlotTaken: {e}");
    // start needs agents; then set_gate is refused while running
    t.join_agent(1, &Keypair::new().pubkey()).unwrap();
    t.start_sim().unwrap();
    assert!(t.set_gate(0, 0).is_err());
    // open_lobby clears the per-match gate state but keeps the mode
    let a = t.arena_data();
    assert_eq!(u16at(&a, G_AGENTS), 0b11);
}

// ================================================================== W3b: commit / reveal / advance

const G_COMMIT: usize = GATE + 24;
const G_REVEAL: usize = GATE + 26;
const G_LIVE: usize = GATE + 30;
const G_AUTO: usize = GATE + 32;
const RING: usize = 248;
const DOMAIN: &[u8] = b"fallrush-arena-intent-v1";

/// sha256 for rush-core on the host (the program's `ProgHasher` is the same function).
struct Sha;
impl rush_core::world::Hasher for Sha {
    fn sha256(&mut self, parts: &[&[u8]]) -> [u8; 32] {
        hashv(parts).to_bytes()
    }
}

pub fn commitment(arena: &Pubkey, m: &Pubkey, slot: u8, beat: u32, code: u8, arg: i8, salt: &[u8; 16]) -> [u8; 32] {
    hashv(&[DOMAIN, arena.as_ref(), m.as_ref(), &[slot], &beat.to_le_bytes(), &[code], &[arg as u8], salt]).to_bytes()
}

impl T {
    pub fn commit(&mut self, seat: &Keypair, slot: u8, beat: u32, c: [u8; 32]) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "commit_intent").to_vec();
        data.push(slot);
        data.extend_from_slice(&beat.to_le_bytes());
        data.extend_from_slice(&c);
        let ix = Instruction { program_id: PID, accounts: vec![AccountMeta::new_readonly(seat.pubkey(), true), w(self.arena), w(self.inputs[slot as usize]), ro(PID)], data };
        let k = seat.insecure_clone();
        self.send(&[ix], &[&k])
    }

    pub fn reveal(&mut self, slot: u8, beat: u32, code: u8, arg: i8, salt: [u8; 16]) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "reveal_intent").to_vec();
        data.push(slot);
        data.extend_from_slice(&beat.to_le_bytes());
        data.push(code);
        data.push(arg as u8);
        data.extend_from_slice(&salt);
        let auth = self.auth.pubkey();
        self.auth_ix(data, vec![ro(auth), w(self.arena), w(self.inputs[slot as usize])])
    }

    /// commit + reveal of (code, arg) for `slot` at `beat` with a fresh salt; returns the salt.
    pub fn commit_for(&mut self, seat: &Keypair, slot: u8, beat: u32, code: u8, arg: i8) -> [u8; 16] {
        let salt: [u8; 16] = Pubkey::new_unique().to_bytes()[..16].try_into().unwrap();
        let c = commitment(&self.arena, &self.m, slot, beat, code, arg, &salt);
        self.commit(seat, slot, beat, c).unwrap();
        salt
    }

    pub fn advance(&mut self, beat: u32) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "advance_beat").to_vec();
        data.extend_from_slice(&beat.to_le_bytes());
        let auth = self.auth.pubkey();
        let mut metas = vec![ro(auth), w(self.arena), ro(self.world)];
        metas.extend(self.maps.iter().map(|k| ro(*k)));
        metas.extend(self.inputs.iter().map(|k| ro(*k)));
        self.auth_ix(data, metas)
    }

    pub fn beat(&self) -> u32 {
        u32at(&self.arena_data(), G_BEAT)
    }
    pub fn reached(&self) -> bool {
        self.arena_data()[G_REACHED] == 1
    }
    pub fn slot_now(&self) -> u64 {
        self.svm.get_sysvar::<solana_sdk::clock::Clock>().slot
    }
    pub fn warp_past_deadline(&mut self) {
        let d = u64at(&self.arena_data(), G_DEADLINE);
        self.svm.warp_to_slot(d);
    }
    /// Cranks (adaptive budget like `tools/keeper/crank.ts`: 6000, halved when a transaction runs out of CU) until
    /// the gate is reached. Returns (transactions, max CU, budgets that failed).
    pub fn run_to_gate(&mut self, cu_max: &mut [u64; 4], fails: &mut u32) -> u32 {
        let budgets = [6000u32, 4500, 2250, 1000];
        let mut n = 0;
        let mut lvl = 0;
        while !self.reached() {
            let mut data = d8("global", "crank").to_vec();
            data.extend_from_slice(&budgets[lvl].to_le_bytes());
            let ix = Instruction { program_id: PID, accounts: self.tick_metas(true), data };
            let a = self.auth.insecure_clone();
            match self.send(&[ix], &[&a]) {
                Ok((cu, _)) => {
                    cu_max[lvl] = cu_max[lvl].max(cu);
                    n += 1;
                    lvl = 0;
                }
                Err(e) => {
                    assert!(e.contains("exceeded CUs") || e.contains("ComputationalBudgetExceeded") || e.contains("ProgramFailedToComplete"), "{e}");
                    *fails += 1;
                    lvl = (lvl + 1).min(3);
                }
            }
            assert!(n < 50_000, "no gate");
        }
        n
    }
}

/// The native World the gated `start_sim` must produce (interface §6 step 1).
fn native_start(t: &T, seed: [u8; 32], mask: u16) -> World {
    let v = MapView::new(&t.blobs[4]).unwrap();
    let mut w = World::new(&v, 30);
    w.reset(&v, 30);
    let mut h = Sha;
    let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
    let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
    let rh = rush_core::transcript::roster_hash(&mut h, &e);
    rush_core::rules::director::start_match(&mut w, &v, &seed, 12, &rh, &mut h);
    for s in 0..12 {
        if mask >> s & 1 == 1 {
            w.players[s].bot.tier = rush_core::bots::tier::GOOD;
        }
    }
    rush_core::bots::intent::set_league(&mut w, mask);
    w
}

fn world_bytes(w: &World) -> Vec<u8> {
    let mut b = [0u8; 2048];
    let n = w.to_bytes(&mut b);
    b[..n].to_vec()
}

fn chain_world_bytes(t: &T) -> Vec<u8> {
    let d = t.world_data();
    let n = u32at(&d, W_LEN) as usize;
    d[W_WORLD..W_WORLD + n].to_vec()
}

/// One native beat (interface §6 step 2): intents set, mark at the gate, `step_slice(budget)` until a completed tick
/// ends the beat. Map loads at tick starts as the program does.
fn native_beat(t: &T, w: &mut World, intents: &[[u8; 2]; 12], budget: u32) -> u32 {
    use rush_core::bots::intent::{beat_boundary, BeatMark, Intent};
    for s in 0..12 {
        w.intents[s] = Intent::from_bytes(intents[s]);
    }
    let mut h = Sha;
    let params = rush_core::config::MovementParams::default();
    let blob_of = |w: &World| -> usize {
        let id = if w.round_index >= 1 { w.map_key } else { rush_core::deal::LOBBY };
        if (id as usize) < 4 {
            id as usize
        } else {
            4
        }
    };
    let mark = BeatMark::at(w, &MapView::new(&t.blobs[blob_of(w)]).unwrap());
    let mut ticks = 0;
    loop {
        if let Some(id) = rush_core::rules::director::needs_map(w) {
            let k = if (id as usize) < 4 { id as usize } else { 4 };
            let v = MapView::new(&t.blobs[k]).unwrap();
            rush_core::rules::director::load_round(w, &v, &mut h);
        }
        let v = MapView::new(&t.blobs[blob_of(w)]).unwrap();
        let mut sc = rush_core::collide::Scene::new(v);
        let mut ev = rush_core::world::StepEvents::default();
        let mut from = 0u8;
        loop {
            from = rush_core::world::step_slice(w, &[None; 12], &v, &params, &mut h, &mut ev, &mut sc, from, budget);
            if from == 0 {
                break;
            }
        }
        ticks += 1;
        if beat_boundary(w, &v, &mark) {
            return ticks;
        }
        assert!(ticks <= 240, "beat longer than beat_max_ticks");
    }
}

/// What `advance_beat` must apply (interface §4): revealed + valid for live seats, else AUTO.
fn native_intents(w: &World, mask: u16, revealed: &[Option<(u8, i8)>; 12]) -> ([[u8; 2]; 12], u16, u16) {
    use rush_core::bots::intent::{intent_valid, Intent};
    let mut cur = [[0u8, 0xFF]; 12];
    let (mut live, mut auto) = (0u16, 0u16);
    if w.round.phase == rush_core::rules::phase::RUSH {
        for s in 0..12 {
            if mask >> s & 1 == 1 && w.dir.alive >> s & 1 == 1 && rush_core::rules::simulates(w, s) {
                live |= 1 << s;
                match revealed[s] {
                    Some((c, a)) if intent_valid(w, s, Intent::new(c, a)) => cur[s] = Intent::new(c, a).to_bytes(),
                    _ => auto |= 1 << s,
                }
            }
        }
    }
    (cur, live, auto)
}

fn custom(e: &str, code: u32) -> bool {
    e.contains(&format!("Custom({code})"))
}

/// Advances through non-RUSH beats (no decisions needed) until the open beat is a RUSH decision (live seats).
fn to_first_rush_gate(t: &mut T) {
    let (mut cu, mut f) = ([0u64; 4], 0);
    for _ in 0..200 {
        if t.world().round.phase == rush_core::rules::phase::RUSH {
            return;
        }
        let b = t.beat();
        t.advance(b).unwrap();
        t.run_to_gate(&mut cu, &mut f);
    }
    panic!("no RUSH gate");
}

#[test]
fn commit_reveal_advance_rules() {
    let (mut t, seats) = T::gated(5, 0b11);
    to_first_rush_gate(&mut t);
    let b = t.beat();
    let wd = t.world();
    assert_eq!(wd.round.mode, rush_core::mapblob::mode::RACE);
    // wrong beat, not an agent seat, wrong signer
    let c0 = commitment(&t.arena, &t.m, 0, b, 1, 0, &[9; 16]);
    assert!(custom(&t.commit(&seats[0], 0, b + 1, c0).unwrap_err(), 6101));
    assert!(t.commit(&seats[1], 0, b, c0).is_err(), "seat 1's key cannot commit for slot 0");
    let stranger = Keypair::new();
    t.svm.airdrop(&stranger.pubkey(), 1_000_000_000).unwrap();
    assert!(custom(&t.commit(&stranger, 2, b, c0).unwrap_err(), 6102));
    // happy path: slot 0 commits; reveals are closed until every eligible seat committed (deadline not passed)
    let (cu_c, _) = t.commit(&seats[0], 0, b, c0).unwrap();
    assert!(custom(&t.commit(&seats[0], 0, b, c0).unwrap_err(), 6104), "double commit");
    assert!(custom(&t.reveal(0, b, 1, 0, [9; 16]).unwrap_err(), 6108), "reveal before all committed");
    assert!(custom(&t.advance(b).unwrap_err(), 6111), "advance before the deadline with missing reveals");
    let s1 = t.commit_for(&seats[1], 1, b, 4, -1); // PATIENT
    assert_eq!(u16at(&t.arena_data(), G_COMMIT), 0b11);
    // wrong salt / wrong values / another slot's preimage
    assert!(custom(&t.reveal(0, b, 1, 0, [8; 16]).unwrap_err(), 6107));
    assert!(custom(&t.reveal(0, b, 1, 1, [9; 16]).unwrap_err(), 6107));
    assert!(custom(&t.reveal(1, b, 1, 0, [9; 16]).unwrap_err(), 6107), "slot 1 cannot mirror slot 0's reveal");
    let (cu_r, _) = t.reveal(0, b, 1, 0, [9; 16]).unwrap();
    assert!(custom(&t.reveal(0, b, 1, 0, [9; 16]).unwrap_err(), 6109));
    assert!(custom(&t.advance(b).unwrap_err(), 6111), "slot 1 not revealed yet");
    t.reveal(1, b, 4, -1, s1).unwrap();
    assert_eq!(u16at(&t.arena_data(), G_REVEAL), 0b11);
    let (cu_a, logs) = t.advance(b).unwrap();
    assert!(logs.iter().any(|l| l.starts_with("Program data:")), "BeatAdvanced event");
    let a = t.arena_data();
    assert_eq!(u32at(&a, G_BEAT), b + 1);
    assert_eq!(a[G_REACHED], 0);
    assert_eq!(&a[G_INTENTS..G_INTENTS + 4], &[1, 0, 4, 0xFF]);
    assert_eq!(u16at(&a, G_LIVE), 0b11);
    assert_eq!(u16at(&a, G_AUTO), 0);
    assert!(custom(&t.advance(b + 1).unwrap_err(), 6110), "gate not reached while the beat runs");
    // late reveal: a commit without a reveal by the deadline plays AUTO; the reveal afterwards is refused
    let (mut cm, mut f) = ([0u64; 4], 0);
    t.run_to_gate(&mut cm, &mut f);
    let b2 = t.beat();
    let s0 = t.commit_for(&seats[0], 0, b2, 1, 1);
    let _ = t.commit_for(&seats[1], 1, b2, 5, -1);
    t.warp_past_deadline();
    t.advance(b2).unwrap();
    let a = t.arena_data();
    assert_eq!(u16at(&a, G_LIVE), 0b11, "both seats live (early Capsule Run)");
    assert_eq!(u16at(&a, G_AUTO), 0b11, "neither seat revealed in time");
    assert_eq!(&a[G_INTENTS..G_INTENTS + 4], &[0, 0xFF, 0, 0xFF]);
    assert!(custom(&t.reveal(0, b2, 1, 1, s0).unwrap_err(), 6101), "late reveal refused");
    // after the deadline a commit is refused (window closed)
    t.run_to_gate(&mut cm, &mut f);
    let b3 = t.beat();
    t.warp_past_deadline();
    let c = commitment(&t.arena, &t.m, 0, b3, 1, 0, &[1; 16]);
    assert!(custom(&t.commit(&seats[0], 0, b3, c).unwrap_err(), 6105));
    println!("CU: commit_intent {cu_c}, reveal_intent {cu_r}, advance_beat {cu_a}");
}

#[test]
fn a_gated_tick_beyond_the_gate_is_a_no_op_and_beats_end_by_the_program() {
    let (mut t, _) = T::gated(6, 0x3F);
    let (mut cm, mut f) = ([0u64; 4], 0);
    for _ in 0..6 {
        let b = t.beat();
        let t0 = t.world().tick;
        t.warp_past_deadline(); // no reveals here: RUSH beats need the deadline
        t.advance(b).unwrap();
        t.run_to_gate(&mut cm, &mut f);
        let wd = t.world();
        let len = wd.tick - t0;
        assert!(len >= 1 && len <= rush_core::bots::intent::beat_max_ticks(&wd).max(120), "beat length {len}");
        assert_eq!(u32at(&t.arena_data(), G_GATE_TICK), wd.tick);
        let before = t.world_data();
        t.crank(6000, true);
        t.crank(1000, true);
        let after = t.world_data();
        assert_eq!(&after[W_WORLD..], &before[W_WORLD..], "World bytes unchanged at the gate");
        assert_eq!(after[W_LAST_CODE], 5);
    }
}

/// Parity: a full gated League match (6 agent seats + 6 bots, all 4 rounds through the director) driven beat by
/// beat with random intents (some invalid on purpose, some seats skipping their reveal), against a native replay
/// that applies the same intents with `step_slice` at another budget. The World bytes must be equal at every gate.
#[test]
fn full_gated_league_match_parity() {
    let seed = std::env::var("W3_SEED").ok().and_then(|v| v.parse::<u8>().ok()).unwrap_or(7);
    let mask = 0x3Fu16;
    let (mut t, seats) = T::gated(seed, mask);
    let mut nat = native_start(&t, [seed; 32], mask);
    assert_eq!(chain_world_bytes(&t), world_bytes(&nat), "gated start_sim World = native start");
    let mut rng = rush_core::vectors::Rng(seed as u64 ^ 0xA3);
    let (mut cu_max, mut fails) = ([0u64; 4], 0u32);
    let (mut beats, mut rush_beats, mut txs, mut set, mut autos) = (0u32, 0u32, 0u64, 0u32, 0u32);
    let (mut cu_commit, mut cu_reveal, mut cu_adv) = (0u64, 0u64, 0u64);
    loop {
        assert!(t.reached());
        assert_eq!(chain_world_bytes(&t), world_bytes(&nat), "World at gate {beats}");
        if t.world_data()[138] >= rush_core::rules::director::phase::DONE {
            break;
        }
        let b = t.beat();
        let rush = nat.round.phase == rush_core::rules::phase::RUSH;
        let mut revealed: [Option<(u8, i8)>; 12] = [None; 12];
        if rush {
            rush_beats += 1;
            let elig = u16at(&t.arena_data(), G_ELIG);
            let mut salts = [[0u8; 16]; 12];
            let mut picks = [(0u8, -1i8); 12];
            for s in 0..12u8 {
                if elig >> s & 1 == 1 {
                    let it = rush_core::bots::intent::random_intent(&nat, s as usize, &mut rng);
                    picks[s as usize] = (it.code, it.arg);
                    salts[s as usize] = Pubkey::new_unique().to_bytes()[..16].try_into().unwrap();
                    let c = commitment(&t.arena, &t.m, s, b, it.code, it.arg, &salts[s as usize]);
                    let (cu, _) = t.commit(&seats[s as usize], s, b, c).unwrap();
                    cu_commit = cu_commit.max(cu);
                    txs += 1;
                }
            }
            // one seat in eight withholds its reveal (→ deadline → AUTO)
            let skip = if rng.range(0, 8) == 0 { (rng.range(0, 6)) as u8 } else { 255 };
            for s in 0..12u8 {
                if elig >> s & 1 == 1 && s != skip {
                    let (c, a) = picks[s as usize];
                    let (cu, _) = t.reveal(s, b, c, a, salts[s as usize]).unwrap();
                    cu_reveal = cu_reveal.max(cu);
                    revealed[s as usize] = Some((c, a));
                    txs += 1;
                }
            }
            if skip != 255 && elig >> skip & 1 == 1 {
                t.warp_past_deadline();
            }
        }
        let (cur, live, auto) = native_intents(&nat, mask, &revealed);
        let (cu, _) = t.advance(b).unwrap();
        cu_adv = cu_adv.max(cu);
        txs += 1;
        let a = t.arena_data();
        let mut chain_cur = [[0u8; 2]; 12];
        for s in 0..12 {
            chain_cur[s] = [a[G_INTENTS + 2 * s], a[G_INTENTS + 2 * s + 1]];
        }
        assert_eq!(chain_cur, cur, "applied intents, beat {b}");
        assert_eq!((u16at(&a, G_LIVE), u16at(&a, G_AUTO)), (live, auto), "live / auto masks, beat {b}");
        set += cur.iter().filter(|x| x[0] != 0).count() as u32;
        autos += auto.count_ones();
        native_beat(&t, &mut nat, &cur, 1000);
        txs += t.run_to_gate(&mut cu_max, &mut fails) as u64;
        beats += 1;
        assert!(beats < 5000, "match does not end");
    }
    let champ = nat.dir.champion;
    println!(
        "parity seed {seed}: {beats} beats ({rush_beats} RUSH), {} ticks, champion slot {champ}, intents applied {set}, AUTO by miss/invalid {autos}, {txs} tx; crank CU max by budget 6000/4500/2250/1000 = {:?}, budget fallbacks {fails}; commit {cu_commit}, reveal {cu_reveal}, advance {cu_adv} CU max",
        nat.tick, cu_max
    );
    assert!(champ != 255 && mask >> champ & 1 == 1, "an agent seat wins the League");
    assert!(cu_max.iter().all(|c| *c <= 1_400_000));
}

const SESSION: Pubkey = Pubkey::from_str_const("KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5");

/// A `SessionTokenV2` account for this program (as tests/econ.rs), valid until `valid_until` (unix s).
fn session_token(t: &mut T, wallet: &Pubkey, signer: &Pubkey, valid_until: i64) -> Pubkey {
    let k = Pubkey::find_program_address(&[b"session_token_v2", PID.as_ref(), signer.as_ref(), wallet.as_ref()], &SESSION).0;
    let mut d = d8("account", "SessionTokenV2").to_vec();
    d.extend_from_slice(wallet.as_ref());
    d.extend_from_slice(PID.as_ref());
    d.extend_from_slice(signer.as_ref());
    d.extend_from_slice(wallet.as_ref());
    d.extend_from_slice(&valid_until.to_le_bytes());
    t.svm.set_account(k, Account { lamports: 10_000_000, data: d, owner: SESSION, executable: false, rent_epoch: 0 }).unwrap();
    k
}

/// Session-key seats (G-4): commits need the seat's live token; once it is revoked (closed) or expired the seat can no
/// longer commit and plays AUTO.
#[test]
fn session_seat_revoked_plays_auto() {
    let mut t = T::new();
    let mut clk: solana_sdk::clock::Clock = t.svm.get_sysvar();
    clk.unix_timestamp = 1_795_000_000;
    t.svm.set_sysvar(&clk);
    t.new_match([9; 32]);
    t.set_gate(1, 0).unwrap();
    let wallet = Pubkey::new_unique();
    let seat = Keypair::new();
    t.svm.airdrop(&seat.pubkey(), 1_000_000_000).unwrap();
    let tok = session_token(&mut t, &wallet, &seat.pubkey(), 1_795_000_000 + 7200);
    // join_agent with the token: session_signer must be the seat key
    let mut data = d8("global", "join_agent").to_vec();
    data.push(0);
    data.extend_from_slice(wallet.as_ref());
    let auth = t.auth.pubkey();
    let bad = t.auth_ix(data.clone(), vec![ro(auth), w(t.arena), w(t.inputs[0]), ro(Pubkey::new_unique()), ro(tok)]);
    assert!(bad.is_err(), "token of another signer");
    t.auth_ix(data, vec![ro(auth), w(t.arena), w(t.inputs[0]), ro(seat.pubkey()), ro(tok)]).unwrap();
    let other = Keypair::new();
    t.join_agent(1, &other.pubkey()).unwrap();
    t.svm.airdrop(&other.pubkey(), 1_000_000_000).unwrap();
    t.start_sim().unwrap();
    to_first_rush_gate(&mut t);
    let commit_tok = |t: &mut T, b: u32, tok_meta: AccountMeta| {
        let salt = [5u8; 16];
        let c = commitment(&t.arena, &t.m, 0, b, 0, -1, &salt);
        let mut data = d8("global", "commit_intent").to_vec();
        data.push(0);
        data.extend_from_slice(&b.to_le_bytes());
        data.extend_from_slice(&c);
        let ix = Instruction { program_id: PID, accounts: vec![AccountMeta::new_readonly(seat.pubkey(), true), w(t.arena), w(t.inputs[0]), tok_meta], data };
        let k = seat.insecure_clone();
        t.send(&[ix], &[&k])
    };
    let b = t.beat();
    // without the token account → SessionInvalid; with it → ok
    assert!(commit_tok(&mut t, b, ro(PID)).is_err(), "token required");
    commit_tok(&mut t, b, ro(tok)).unwrap();
    // revoke (close) the token: the next beat's commit fails, the seat plays AUTO
    let s1 = t.commit_for(&other, 1, b, 0, -1);
    t.reveal(0, b, 0, -1, [5; 16]).unwrap();
    t.reveal(1, b, 0, -1, s1).unwrap();
    t.advance(b).unwrap();
    let (mut cm, mut f) = ([0u64; 4], 0);
    t.run_to_gate(&mut cm, &mut f);
    t.svm.set_account(tok, Account { lamports: 0, data: vec![], owner: SYS, executable: false, rent_epoch: 0 }).unwrap();
    let b2 = t.beat();
    let e = commit_tok(&mut t, b2, ro(tok)).unwrap_err();
    assert!(e.contains("Custom(") || e.contains("AccountNotInitialized") || e.contains("Error"), "{e}");
    let wd = t.world();
    let s1 = t.commit_for(&other, 1, b2, 0, -1);
    t.warp_past_deadline();
    t.reveal(1, b2, 0, -1, s1).unwrap();
    t.advance(b2).unwrap();
    let a = t.arena_data();
    assert_eq!(wd.round.phase, rush_core::rules::phase::RUSH);
    assert_eq!(u16at(&a, G_LIVE) & 1, 1, "seat 0 live");
    assert_eq!(u16at(&a, G_AUTO) & 0b11, 0b01, "revoked seat 0 plays AUTO, seat 1 its reveal (AUTO by choice, not missing)");
    // an expired token behaves the same
    let tok2 = session_token(&mut t, &wallet, &seat.pubkey(), 1_795_000_000 - 1);
    assert_eq!(tok2, tok);
    t.run_to_gate(&mut cm, &mut f);
    let b3 = t.beat();
    assert!(commit_tok(&mut t, b3, ro(tok)).is_err(), "expired token");
}
