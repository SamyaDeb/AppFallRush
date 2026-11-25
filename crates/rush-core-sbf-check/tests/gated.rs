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
