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
    /// The arena's DropQueue once econ is set up (passed to cranks and `advance_beat`, interface §4).
    pub dq: Option<Pubkey>,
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
        let mut t = T { svm, auth, config, arena, world, evlog, inputs, maps, blobs, m: Pubkey::default(), dq: None };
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
        // W3c (review M2): a gated start needs the arena's econ accounts (DropQueue + 5 Markets), so every test arena
        // has them (created only; `econ_setup` opens the markets for a match)
        let a = t.auth.insecure_clone();
        for k in 0..6u64 {
            let target = if k < 5 { pda(&[b"market", &[ARENA_ID], &[k as u8]]) } else { pda(&[b"drops", arena.as_ref()]) };
            t.econ(&a, 5, ARENA_ID as u64, k, vec![ro(config), ro(arena), w(target), ro(SYS)]).unwrap();
        }
        t
    }

    /// The gated start's remaining accounts (review M2): drop_queue, market_0 … market_4.
    pub fn econ_metas(&self) -> Vec<AccountMeta> {
        let mut v = vec![ro(pda(&[b"drops", self.arena.as_ref()]))];
        v.extend((0..5u8).map(|k| ro(pda(&[b"market", &[ARENA_ID], &[k]]))));
        v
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
        self.create_dealt(seed);
        self.open_lobby();
    }

    /// `create_match` + Dealt by raw patch (VRF seed `seed`); `self.m` = the new match.
    pub fn create_dealt(&mut self, seed: [u8; 32]) {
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
    }

    pub fn open_lobby(&mut self) {
        let (m, auth) = (self.m, self.auth.pubkey());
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
        self.join_agent_as(slot, seat, &Pubkey::default(), b"")
    }

    /// W3c: `join_agent(slot, wallet = the agent's claim key, callsign)` + the lobby's Match (last account).
    pub fn join_agent_as(&mut self, slot: u8, seat: &Pubkey, wallet: &Pubkey, callsign: &[u8]) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "join_agent").to_vec();
        data.push(slot);
        data.extend_from_slice(wallet.as_ref());
        let mut cs = [0u8; 32];
        cs[..callsign.len()].copy_from_slice(callsign);
        data.extend_from_slice(&cs);
        let (auth, m) = (self.auth.pubkey(), self.m);
        // optional session_token = None (the program id)
        self.auth_ix(data, vec![ro(auth), w(self.arena), w(self.inputs[slot as usize]), ro(*seat), ro(PID), w(m)])
    }

    pub fn start_sim(&mut self) -> Result<(u64, Vec<String>), String> {
        let auth = self.auth.pubkey();
        let mut metas = vec![ro(auth), w(self.arena), w(self.world), w(self.m), ro(self.maps[4])];
        metas.extend(self.econ_metas());
        self.auth_ix(d8("global", "start_sim").to_vec(), metas)
    }

    /// `start_final(slots)` (same accounts as `start_sim`): on a gated arena the v1.1 `final_only` start.
    pub fn start_final(&mut self, slots: [u8; 3]) -> Result<(u64, Vec<String>), String> {
        let auth = self.auth.pubkey();
        let mut data = d8("global", "start_final").to_vec();
        data.extend_from_slice(&slots);
        let mut metas = vec![ro(auth), w(self.arena), w(self.world), w(self.m), ro(self.maps[4])];
        metas.extend(self.econ_metas());
        self.auth_ix(data, metas)
    }

    pub fn tick_metas(&self, arena_writable: bool) -> Vec<AccountMeta> {
        let mut v = vec![if arena_writable { w(self.arena) } else { ro(self.arena) }, w(self.world), w(self.evlog), w(self.m)];
        v.extend(self.maps.iter().map(|k| ro(*k)));
        v.extend(self.inputs.iter().map(|k| ro(*k)));
        if let Some(dq) = self.dq {
            v.push(ro(dq));
        }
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
    // v1.2 (P8): a human cannot join a gated arena at all (GateBadArg; v1.1 refused only agent seats, SlotTaken)
    let human = Keypair::new();
    t.svm.airdrop(&human.pubkey(), 1_000_000_000).unwrap();
    let mut data = d8("global", "join_lobby").to_vec();
    data.extend_from_slice(&[0, 0]);
    data.extend_from_slice(human.pubkey().as_ref());
    let ix = Instruction { program_id: PID, accounts: vec![AccountMeta::new_readonly(human.pubkey(), true), w(t.arena), w(t.inputs[0]), ro(PID)], data };
    let e = t.send(&[ix], &[&human]).unwrap_err();
    assert!(e.contains("Custom(6113)"), "GateBadArg: {e}");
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
        // v1.2 (P2): the DropQueue PDA is always required, whether or not it exists
        metas.push(ro(self.dq_key()));
        self.auth_ix(data, metas)
    }

    /// The arena's DropQueue PDA (`["drops", arena]`).
    pub fn dq_key(&self) -> Pubkey {
        pda(&[b"drops", self.arena.as_ref()])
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
        let mut st = Cranks::default();
        let (n, _) = self.run_gate(&mut st);
        for k in 0..4 {
            cu_max[k] = cu_max[k].max(st.cu_max[k]);
        }
        *fails += st.fails.iter().sum::<u32>();
        n
    }

    /// `run_to_gate` with full crank statistics; returns (landed cranks, logs of the crank that reached the gate).
    pub fn run_gate(&mut self, st: &mut Cranks) -> (u32, Vec<String>) {
        let budgets = [6000u32, 4500, 2250, 1000];
        let mut n = 0;
        let mut lvl = 0;
        let mut last = Vec::new();
        let (mut prev, mut same) = (self.world_data(), 0u32);
        while !self.reached() {
            let mut data = d8("global", "crank").to_vec();
            data.extend_from_slice(&budgets[lvl].to_le_bytes());
            let ix = Instruction { program_id: PID, accounts: self.tick_metas(true), data };
            let a = self.auth.insecure_clone();
            match self.send(&[ix], &[&a]) {
                Ok((cu, logs)) => {
                    st.cu_max[lvl] = st.cu_max[lvl].max(cu);
                    st.landed[lvl] += 1;
                    st.cu_sum += cu;
                    n += 1;
                    lvl = 0;
                    last = logs;
                    let now = self.world_data();
                    same = if now == prev { same + 1 } else { 0 };
                    prev = now;
                    if same >= 20 {
                        let a = self.arena_data();
                        panic!("crank stall: World unchanged for 20 landed cranks; tick {} part {} gate[{}..{}] = {:?}; last logs {:#?}",
                            u32at(&prev, W_TICK), prev[W_PART], GATE, GATE + 40, &a[GATE..GATE + 40], last);
                    }
                }
                Err(e) => {
                    assert!(e.contains("exceeded CUs") || e.contains("ComputationalBudgetExceeded") || e.contains("ProgramFailedToComplete"), "{e}");
                    st.fails[lvl] += 1;
                    if lvl == 3 {
                        stall_probe(self);
                        let w = self.world_data();
                        panic!("crank fails at the lowest budget (1000): tick {} part {} phase {}; error {}",
                            u32at(&w, W_TICK), w[W_PART], w[138], e);
                    }
                    lvl += 1;
                }
            }
            if n >= 3000 {
                let (w, a) = (self.world_data(), self.arena_data());
                panic!("no gate after 3000 cranks: tick {} part {} phase {} gate[{}..{}] = {:?}; last logs {:#?}",
                    u32at(&w, W_TICK), w[W_PART], w[138], GATE, GATE + 40, &a[GATE..GATE + 40], last);
            }
        }
        (n, last)
    }
}

/// Crank statistics by budget level (6000, 4500, 2250, 1000).
#[derive(Default, Debug, Clone)]
pub struct Cranks {
    pub landed: [u64; 4],
    pub fails: [u32; 4],
    pub cu_max: [u64; 4],
    pub cu_sum: u64,
}

/// The native World the gated `start_sim` must produce (interface §6 step 1).
#[allow(dead_code)]
fn native_start(t: &T, seed: [u8; 32], mask: u16) -> World {
    native_start_cfg(t, seed, mask, None)
}

/// `native_start`, or with `final_alive` the v1.1 gated `start_final` (`director::start_final`, the rest eliminated
/// in round 3, reason 0).
fn native_start_cfg(t: &T, seed: [u8; 32], mask: u16, final_alive: Option<u16>) -> World {
    let v = MapView::new(&t.blobs[4]).unwrap();
    let mut w = World::new(&v, 30);
    w.reset(&v, 30);
    let mut h = Sha;
    let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
    let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
    let rh = rush_core::transcript::roster_hash(&mut h, &e);
    match final_alive {
        None => rush_core::rules::director::start_match(&mut w, &v, &seed, 12, &rh, &mut h),
        Some(alive) => rush_core::rules::director::start_final(&mut w, &v, &seed, 12, &rh, alive, &[0; 12], &mut h),
    }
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

/// Native timing of the pieces of the tick a crank cannot finish (run when a crank fails at the lowest budget):
/// which part of `step_slice` the work meter does not see. Also writes the World and intents to
/// `programs/target/w3-preview/stall-<tick>.bin` for the core session.
fn stall_probe(t: &T) {
    use rush_core::bots::intent::Intent;
    use rush_core::world::{StepEvents, BOT_WORK};
    use std::time::Instant;
    let bytes = chain_world_bytes(t);
    let a = t.arena_data();
    let intents: Vec<[u8; 2]> = (0..12).map(|s| [a[G_INTENTS + 2 * s], a[G_INTENTS + 2 * s + 1]]).collect();
    let mk = || {
        let mut w: Box<World> = Box::new(unsafe { std::mem::zeroed() });
        assert!(w.load_from(&bytes));
        for s in 0..12 {
            w.intents[s] = Intent::from_bytes(intents[s]);
        }
        w
    };
    let w0 = mk();
    let dir = root().join("programs/target/w3-preview");
    std::fs::create_dir_all(&dir).unwrap();
    let mut f = bytes.clone();
    f.extend(intents.iter().flatten());
    std::fs::write(dir.join(format!("stall-{}.bin", w0.tick + 1)), &f).unwrap();
    let id = if w0.round_index >= 1 { w0.map_key } else { rush_core::deal::LOBBY };
    let v = MapView::new(&t.blobs[if (id as usize) < 4 { id as usize } else { 4 }]).unwrap();
    let params = rush_core::config::MovementParams::default();
    let mut h = Sha;
    eprintln!("stall probe: tick {} mode {} round_phase {} alive {:012b} intents {:?}", w0.tick + 1, w0.round.mode, w0.round.phase, w0.dir.alive, intents);
    // the whole tick, then 5 normal ticks after it for scale
    let mut w = mk();
    for k in 0..6 {
        let mut sc = rush_core::collide::Scene::new(v);
        let mut ev = StepEvents::default();
        let c = Instant::now();
        let r = rush_core::world::step_slice(&mut w, &[None; 12], &v, &params, &mut h, &mut ev, &mut sc, 0, u32::MAX);
        eprintln!("  full tick {} ({}): {:?}, work {}, capped {}, next {}", w.tick, if k == 0 { "STALL" } else { "after" }, c.elapsed(), sc.work.get(), ev.capped, r);
    }
    // the pieces of the stalled tick, in step_slice order
    let mut w = mk();
    let mut sc = rush_core::collide::Scene::new(v);
    let mut ev = StepEvents::default();
    w.tick += 1;
    let tick = w.tick;
    let c = Instant::now();
    rush_core::rules::director::before_tick(&mut w, &v, tick, &mut h, &mut ev);
    eprintln!("  before_tick {:?}", c.elapsed());
    let cfg = w.motor_config(&params);
    let c = Instant::now();
    rush_core::world::pose_scene_into(&mut sc, &w, &v, &cfg, tick);
    eprintln!("  pose_scene_into {:?} work {}", c.elapsed(), sc.work.get());
    let c = Instant::now();
    rush_core::rules::begin_tick(&mut w, &v, tick, &mut ev);
    eprintln!("  begin_tick {:?}", c.elapsed());
    for slot in 0..12 {
        if !w.players[slot].active() || !rush_core::rules::simulates(&w, slot) {
            continue;
        }
        let wk = sc.work.get();
        sc.work_cap.set(wk.saturating_add(BOT_WORK));
        let c = Instant::now();
        let cmd = if w.players[slot].is_bot() { rush_core::bots::bot_input(slot, &mut w, &v, &sc) } else { Default::default() };
        sc.work_cap.set(u32::MAX);
        eprintln!("  slot {slot} bot_input {:?} work {} intent {:?} cmd ({},{},{})", c.elapsed(), sc.work.get() - wk, intents[slot], cmd.move_x, cmd.move_y, cmd.buttons);
    }
    let c = Instant::now();
    rush_core::world::separate(&mut w, &cfg, &sc);
    eprintln!("  separate {:?}", c.elapsed());
    let c = Instant::now();
    rush_core::rules::end_tick(&mut w, &v, &sc, tick, &mut ev);
    eprintln!("  end_tick {:?}", c.elapsed());
}

fn chain_world_bytes(t: &T) -> Vec<u8> {
    let d = t.world_data();
    let n = u32at(&d, W_LEN) as usize;
    d[W_WORLD..W_WORLD + n].to_vec()
}

/// One native beat (interface §6 step 2): intents set, mark at the gate, `step_slice(budget)` until a completed tick
/// ends the beat (v1.1: or the director reaches DONE). Map loads at tick starts as the program does; Chaos Drops
/// `drops[queued .. cut]` enter at the beat's first tick (G-5), with the program's `arg_for` and trigger.
fn native_beat(t: &T, w: &mut World, intents: &[[u8; 2]; 12], budget: u32, drops: &[u8], cut: usize) -> u32 {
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
    let first = w.tick;
    let mut ticks = 0;
    loop {
        if let Some(id) = rush_core::rules::director::needs_map(w) {
            let k = if (id as usize) < 4 { id as usize } else { 4 };
            let v = MapView::new(&t.blobs[k]).unwrap();
            rush_core::rules::director::load_round(w, &v, &mut h);
        }
        if w.tick == first {
            use rush_core::drops;
            let trigger = w.tick + 1 + drops::TELEGRAPH;
            let mut i = drops::queued(&w.drop_queue);
            while i < cut.min(drops.len()) {
                let arg = drops::arg_for(w.hazard_seed, i as u8, drops[i]);
                if !drops::enqueue(&mut w.drop_queue, drops[i], arg, trigger) {
                    break;
                }
                i += 1;
            }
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
        if w.dir.phase >= rush_core::rules::director::phase::DONE || beat_boundary(w, &v, &mark) {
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

/// doc 06 §9: a reveal for a seat that never committed (reveals open after the deadline) is `NoCommit` (6106).
#[test]
fn reveal_without_commit() {
    let (mut t, seats) = T::gated(5, 0b11);
    to_first_rush_gate(&mut t);
    let b = t.beat();
    t.commit_for(&seats[0], 0, b, 4, -1);
    t.warp_past_deadline();
    assert!(custom(&t.reveal(1, b, 4, -1, [1; 16]).unwrap_err(), 6106), "slot 1 never committed");
    println!("reveal without a commit → 6106");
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
    // W3c: a wallet (here the token's authority) needs a callsign (CP-02); the Match is the last account
    let mut cs = [0u8; 32];
    cs[..4].copy_from_slice(b"sess");
    data.extend_from_slice(&cs);
    let (auth, m) = (t.auth.pubkey(), t.m);
    let bad = t.auth_ix(data.clone(), vec![ro(auth), w(t.arena), w(t.inputs[0]), ro(Pubkey::new_unique()), ro(tok), w(m)]);
    assert!(bad.is_err(), "token of another signer");
    t.auth_ix(data, vec![ro(auth), w(t.arena), w(t.inputs[0]), ro(seat.pubkey()), ro(tok), w(m)]).unwrap();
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

// ================================================================== Phase 1 (R1 rebase + R2): interface v1.1
//
// v1.1 rules checked here: `elig_mask` = agent & alive of the gate World (refreshed when the gate is reached); the
// beat also ends at the tick the director reaches DONE; gated `start_final(slots)` = `rounds: final_only`; harden #12
// inherited (aborted matches never tick, Completed sticky, round_phase refreshed at the gated starts); event payloads
// decoded and checked against the account state (their byte layout is frozen in the interface §8).

const M_ROUND: usize = 129;
const M_SLOTS: usize = 214;
const M_CHAMP: usize = 294;
const ST_COMPLETED: u8 = 5;
const ST_ABORTED: u8 = 6;
const W_PHASE: usize = 138;
const W_ROUND_PHASE: usize = 199;
const G_DROP_CUT: usize = GATE + 34;
const G_DROP_NEXT: usize = GATE + 35;
const DP_DONE: u8 = rush_core::rules::director::phase::DONE;
// tick codes
const TC_NOT_RUNNING: u8 = 2;
const TC_GATED: u8 = 5;

fn seed32(n: u64) -> [u8; 32] {
    let mut s = [0u8; 32];
    s[..8].copy_from_slice(&n.to_le_bytes());
    s
}

// ------------------------------------------------------------------ events (Anchor `emit!` = "Program data: b64")

fn b64(s: &str) -> Vec<u8> {
    let val = |c: u8| -> u32 {
        match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("base64 {c}"),
        }
    };
    let b: Vec<u8> = s.trim().bytes().filter(|&c| c != b'=').collect();
    let mut out = Vec::new();
    for ch in b.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in ch.iter().enumerate() {
            n |= val(c) << (18 - 6 * i);
        }
        for i in 0..ch.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    out
}

/// Payloads (after the 8-byte discriminator `sha256("event:<Name>")[..8]`) of every `name` event in `logs`.
fn events(logs: &[String], name: &str) -> Vec<Vec<u8>> {
    let disc = d8("event", name);
    logs.iter().filter_map(|l| l.strip_prefix("Program data: ")).map(b64).filter(|d| d.len() >= 8 && d[..8] == disc).map(|d| d[8..].to_vec()).collect()
}

fn one_event(logs: &[String], name: &str, len: usize) -> Vec<u8> {
    let e = events(logs, name);
    assert_eq!(e.len(), 1, "{name}: one event");
    assert_eq!(e[0].len(), len, "{name}: payload length (interface §8)");
    e[0].clone()
}

fn pk(d: &[u8], o: usize) -> Pubkey {
    Pubkey::new_from_array(d[o..o + 32].try_into().unwrap())
}

// ------------------------------------------------------------------ econ (Chaos Drops)

mod op {
    pub const INIT_CHIPS: u8 = 1;
    pub const FAUCET: u8 = 2;
    pub const INIT_ECON: u8 = 5;
    pub const OPEN_MARKETS: u8 = 6;
    pub const PLACE_BET: u8 = 7;
    pub const SETTLE: u8 = 8;
    pub const BUY_DROP: u8 = 9;
    pub const WRITE_RECEIPT: u8 = 10;
    pub const MINT_REWARDS: u8 = 11;
}

fn chips_of(k: &Pubkey) -> Pubkey {
    pda(&[b"chips", k.as_ref()])
}

impl T {
    fn econ(&mut self, signer: &Keypair, o: u8, a: u64, b: u64, accs: Vec<AccountMeta>) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "econ").to_vec();
        data.push(o);
        data.extend_from_slice(&a.to_le_bytes());
        data.extend_from_slice(&b.to_le_bytes());
        let mut metas = vec![AccountMeta::new(signer.pubkey(), true)];
        metas.extend(accs);
        let k = signer.insecure_clone();
        self.send(&[Instruction { program_id: PID, accounts: metas, data }], &[&k])
    }

    /// Markets + DropQueue for the arena, opened for `self.m` (lobby open); a buyer with faucet chips.
    fn econ_setup(&mut self) -> Keypair {
        let dq = pda(&[b"drops", self.arena.as_ref()]);
        let markets: [Pubkey; 5] = core::array::from_fn(|k| pda(&[b"market", &[ARENA_ID], &[k as u8]]));
        let a = self.auth.insecure_clone();
        // (INIT_ECON ×6 already ran in T::new)
        let mut accs = vec![ro(self.arena), w(dq)];
        accs.extend(markets.iter().map(|k| w(*k)));
        accs.push(w(self.m));
        self.econ(&a, op::OPEN_MARKETS, 0, 0, accs).unwrap();
        self.dq = Some(dq);
        let buyer = Keypair::new();
        self.svm.airdrop(&buyer.pubkey(), 10_000_000_000).unwrap();
        let c = chips_of(&buyer.pubkey());
        self.econ(&buyer, op::INIT_CHIPS, 0, 0, vec![w(c), ro(SYS)]).unwrap();
        self.econ(&buyer, op::FAUCET, 0, 0, vec![w(c)]).unwrap();
        buyer
    }

    fn buy_drop(&mut self, buyer: &Keypair, kind: u8) -> Result<(u64, Vec<String>), String> {
        let accs = vec![w(chips_of(&buyer.pubkey())), w(self.dq.unwrap()), ro(self.arena), ro(self.world)];
        self.econ(buyer, op::BUY_DROP, kind as u64, 0, accs)
    }

    /// The DropQueue's purchases (kinds, in order).
    fn drop_kinds(&self) -> Vec<u8> {
        match self.dq {
            None => Vec::new(),
            Some(dq) => {
                let d = self.svm.get_account(&dq).unwrap().data;
                (0..d[8 + 84] as usize).map(|i| d[8 + 88 + 40 * i + 36]).collect()
            }
        }
    }

    fn abort_match(&mut self) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "abort_match").to_vec();
        data.push(1);
        let (a, c, m) = (self.auth.pubkey(), self.config, self.m);
        self.auth_ix(data, vec![ro(a), ro(c), w(m)])
    }

    fn arena_auth(&mut self, name: &str) -> Result<(u64, Vec<String>), String> {
        let (a, ar, wd) = (self.auth.pubkey(), self.arena, self.world);
        self.auth_ix(d8("global", name).to_vec(), vec![ro(a), w(ar), ro(wd)])
    }

    fn match_data(&self) -> Vec<u8> {
        self.svm.get_account(&self.m).unwrap().data
    }
}

// ------------------------------------------------------------------ the full-match driver

#[derive(Clone, Copy, Debug)]
enum Sched {
    /// `rush-sim split-check --intents` / the gateway's `Script`: at every RUSH gate `random_intent` for every agent
    /// slot from `Rng(seed ^ 0x5911_7000)`; every eligible seat commits + reveals (the W2 pins).
    W2(u64),
    /// Random from the gate World (`Rng(seed ^ 0xA3)`, ~20 % AUTO, some invalid), one beat in eight a seat withholds
    /// its reveal (→ deadline → AUTO).
    Random(u64),
}

struct Play {
    name: &'static str,
    seed: [u8; 32],
    mask: u16,
    final_slots: Option<[u8; 3]>,
    sched: Sched,
    /// A Chaos Drop of this kind bought at the Final's 3rd RUSH gate (0 = none).
    drop_kind: u8,
}

#[derive(Default, Debug)]
struct Report {
    beats: u32,
    rush: u32,
    ticks: u32,
    champion: u8,
    hash: u64,
    set: u32,
    auto: u32,
    tx: [u64; 3],     // commit, reveal, advance
    cu_max: [u64; 3], // commit, reveal, advance
    cu_sum: [u64; 3],
    cranks: Cranks,
    drop: Option<(u8, u32)>, // (kind, trigger tick)
    slot_out_checked: bool,
}

/// Dump for the gateway preview harness (`scripts/w3-preview-check.sh`): the setup, the start World, then per beat
/// (start tick, applied records, drop cut, purchases, the chain World at the next gate).
struct Dump(Vec<u8>);
impl Dump {
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
}

fn play(p: &Play) -> (T, Report) {
    use rush_core::bots::intent;
    let t0 = std::time::Instant::now();
    let mut t = T::new();
    t.create_dealt(p.seed);
    t.open_lobby();
    let buyer = if p.drop_kind != 0 { Some(t.econ_setup()) } else { None };
    t.set_gate(1, 0).unwrap();
    let mut seats = Vec::new();
    for s in 0..12u8 {
        let k = Keypair::new();
        if p.mask >> s & 1 == 1 {
            t.svm.airdrop(&k.pubkey(), 1_000_000_000).unwrap();
            t.join_agent(s, &k.pubkey()).unwrap();
        }
        seats.push(k);
    }
    // harden #12 on the gated starts: a stale round phase (as a previous match leaves it) is refreshed
    let mut wa = t.svm.get_account(&t.world).unwrap();
    wa.data[W_ROUND_PHASE] = 0xEE;
    t.svm.set_account(t.world, wa).unwrap();
    let (_, logs) = match p.final_slots {
        None => t.start_sim().unwrap(),
        Some(sl) => t.start_final(sl).unwrap(),
    };
    let final_alive = p.final_slots.map(|sl| sl.iter().fold(0u16, |m, &s| m | 1 << s));
    let mut nat = native_start_cfg(&t, p.seed, p.mask, final_alive);
    assert_eq!(chain_world_bytes(&t), world_bytes(&nat), "{}: gated start World = native start", p.name);
    assert_eq!(t.world_data()[W_ROUND_PHASE], nat.round.phase, "round_phase refreshed at the gated start");
    // GatedStart { arena, match_account, agent_mask u16, core_version u16, window_slots u32, deadline_slot u64 }
    let e = one_event(&logs, "GatedStart", 80);
    let a = t.arena_data();
    assert_eq!((pk(&e, 0), pk(&e, 32)), (t.arena, t.m));
    assert_eq!((u16at(&e, 64), u16at(&e, 66), u32at(&e, 68), u64at(&e, 72)), (p.mask, 3, u32at(&a, G_WINDOW), u64at(&a, G_DEADLINE)));
    let mut dump = Dump(b"W3PV1\0\0\0".to_vec());
    dump.0.extend_from_slice(&p.seed);
    dump.u16(p.mask);
    dump.u16(final_alive.unwrap_or(0));
    dump.bytes(&chain_world_bytes(&t));
    let mut rng = match p.sched {
        Sched::W2(s) => rush_core::vectors::Rng(s ^ 0x5911_7000),
        Sched::Random(s) => rush_core::vectors::Rng(s ^ 0xA3),
    };
    let mut r = Report::default();
    let mut final_rush = 0u32;
    let mut events_checked = false;
    loop {
        assert!(t.reached());
        let a = t.arena_data();
        assert_eq!(chain_world_bytes(&t), world_bytes(&nat), "{}: World at gate {}", p.name, r.beats);
        assert_eq!(u16at(&a, G_ELIG), p.mask & nat.dir.alive, "{}: v1.1 elig_mask = agent & alive at gate {}", p.name, r.beats);
        assert_eq!(u32at(&a, G_GATE_TICK), nat.tick);
        if nat.dir.phase >= DP_DONE {
            break;
        }
        let b = t.beat();
        let elig = u16at(&a, G_ELIG);
        let rush = nat.round.phase == rush_core::rules::phase::RUSH;
        let mut revealed: [Option<(u8, i8)>; 12] = [None; 12];
        // an agent seat out of the match cannot commit (SlotOut), checked once per match
        let out = p.mask & !elig;
        if !r.slot_out_checked && out != 0 {
            let s = out.trailing_zeros() as u8;
            let c = commitment(&t.arena, &t.m, s, b, 0, -1, &[3; 16]);
            assert!(custom(&t.commit(&seats[s as usize], s, b, c).unwrap_err(), 6103), "SlotOut");
            r.slot_out_checked = true;
        }
        if rush {
            r.rush += 1;
            let mut picks: [Option<(u8, i8)>; 12] = [None; 12];
            for s in 0..12 {
                let draw = match p.sched {
                    Sched::W2(_) => p.mask >> s & 1 == 1,
                    Sched::Random(_) => elig >> s & 1 == 1,
                };
                if draw {
                    let it = intent::random_intent(&nat, s, &mut rng);
                    picks[s] = Some((it.code, it.arg));
                }
            }
            let skip = match p.sched {
                Sched::Random(_) if rng.range(0, 8) == 0 && elig != 0 => {
                    let k = rng.range(0, elig.count_ones() as i64 - 1) as u32;
                    (0..12u8).filter(|s| elig >> s & 1 == 1).nth(k as usize).unwrap()
                }
                _ => 255,
            };
            let mut salts = [[0u8; 16]; 12];
            for s in 0..12u8 {
                if elig >> s & 1 == 1 {
                    let (code, arg) = picks[s as usize].unwrap();
                    salts[s as usize] = Pubkey::new_unique().to_bytes()[..16].try_into().unwrap();
                    let c = commitment(&t.arena, &t.m, s, b, code, arg, &salts[s as usize]);
                    let (cu, logs) = t.commit(&seats[s as usize], s, b, c).unwrap();
                    r.tx[0] += 1;
                    r.cu_max[0] = r.cu_max[0].max(cu);
                    r.cu_sum[0] += cu;
                    if !events_checked {
                        // IntentCommitted { arena, beat u32, slot u8, commit [32] }
                        let e = one_event(&logs, "IntentCommitted", 69);
                        assert_eq!((pk(&e, 0), u32at(&e, 32), e[36], &e[37..69]), (t.arena, b, s, &c[..]));
                    }
                }
            }
            for s in 0..12u8 {
                if elig >> s & 1 == 1 && s != skip {
                    let (code, arg) = picks[s as usize].unwrap();
                    let (cu, logs) = t.reveal(s, b, code, arg, salts[s as usize]).unwrap();
                    r.tx[1] += 1;
                    r.cu_max[1] = r.cu_max[1].max(cu);
                    r.cu_sum[1] += cu;
                    revealed[s as usize] = Some((code, arg));
                    if !events_checked {
                        // IntentRevealed { arena, beat u32, slot u8, code u8, arg i8 }
                        let e = one_event(&logs, "IntentRevealed", 39);
                        assert_eq!((pk(&e, 0), u32at(&e, 32), e[36], e[37], e[38] as i8), (t.arena, b, s, code, arg));
                        events_checked = true;
                    }
                }
            }
            if skip != 255 {
                t.warp_past_deadline();
            }
            if nat.dir.round == 4 {
                final_rush += 1;
            }
            // G-5: a Chaos Drop bought while this beat's decision window is open enters at the beat's first tick
            if let (Some(buyer), true, None) = (&buyer, final_rush == 3, r.drop) {
                let bk = buyer.insecure_clone();
                t.buy_drop(&bk, p.drop_kind).unwrap();
                r.drop = Some((p.drop_kind, 0)); // trigger set at the advance whose cut takes it (CP-07: one beat later)
            }
        }
        let (cur, live, auto) = native_intents(&nat, p.mask, &revealed);
        let (cu, logs) = t.advance(b).unwrap();
        r.tx[2] += 1;
        r.cu_max[2] = r.cu_max[2].max(cu);
        r.cu_sum[2] += cu;
        let a = t.arena_data();
        let mut chain_cur = [[0u8; 2]; 12];
        for s in 0..12 {
            chain_cur[s] = [a[G_INTENTS + 2 * s], a[G_INTENTS + 2 * s + 1]];
        }
        assert_eq!(chain_cur, cur, "{}: applied intents, beat {b}", p.name);
        assert_eq!((u16at(&a, G_LIVE), u16at(&a, G_AUTO)), (live, auto), "{}: live / auto masks, beat {b}", p.name);
        // BeatAdvanced { arena, beat u32, start_tick u32, deadline_slot u64, live_mask u16, auto_mask u16,
        //                intents [[u8; 2]; 12], drop_cut u8 } = 77 B
        let e = one_event(&logs, "BeatAdvanced", 77);
        assert_eq!((pk(&e, 0), u32at(&e, 32), u32at(&e, 36), u64at(&e, 40)), (t.arena, b, nat.tick, u64at(&a, G_DEADLINE)));
        assert_eq!((u16at(&e, 48), u16at(&e, 50), &e[52..76], e[76]), (live, auto, &a[G_INTENTS..G_INTENTS + 24], a[G_DROP_CUT]));
        r.set += cur.iter().filter(|x| x[0] != 0).count() as u32;
        r.auto += auto.count_ones();
        let kinds = t.drop_kinds();
        let cut = a[G_DROP_CUT] as usize;
        if let Some((k, 0)) = r.drop {
            if cut >= 1 {
                r.drop = Some((k, nat.tick + 1 + rush_core::drops::TELEGRAPH));
            }
        }
        let start_tick = nat.tick;
        native_beat(&t, &mut nat, &cur, 1000, &kinds, cut);
        let (_, clogs) = t.run_gate(&mut r.cranks);
        // GateReached { arena, beat u32, tick u32 } in the crank that ended the beat
        let e = one_event(&clogs, "GateReached", 40);
        assert_eq!((pk(&e, 0), u32at(&e, 32), u32at(&e, 36)), (t.arena, b, nat.tick), "{}: GateReached", p.name);
        dump.u32(start_tick);
        dump.0.extend(cur.iter().flatten());
        dump.0.push(cut as u8);
        dump.0.push(kinds.len() as u8);
        dump.0.extend_from_slice(&kinds);
        dump.bytes(&chain_world_bytes(&t));
        r.beats += 1;
        eprintln!("[{}] beat {} tick {} phase {} landed {:?} fails {:?}", p.name, b, nat.tick, nat.dir.phase, r.cranks.landed, r.cranks.fails);
        assert!(r.beats < 5000, "match does not end");
    }
    // v1.1: the last beat ends at the tick the director reaches DONE
    r.ticks = nat.tick;
    r.champion = nat.dir.champion;
    r.hash = nat.hash();
    assert_eq!(t.world_data()[W_PHASE], DP_DONE);
    // the Match mirrors the director: Completed, champion, the last round played (sticky from here on)
    let md = t.match_data();
    assert_eq!((md[M_STATUS], md[M_CHAMP], md[M_ROUND]), (ST_COMPLETED, r.champion, nat.dir.round), "{}: Match at DONE", p.name);
    assert_eq!(md[M_SLOTS + 4 * r.champion as usize + 2], 1, "champion placement 1");
    // after DONE: cranks are gated no-ops, advance = MatchOver, the Match stays Completed, end_sim frees the arena
    let before = t.world_data();
    t.crank(6000, true);
    assert_eq!(&t.world_data()[W_WORLD..], &before[W_WORLD..]);
    assert_eq!(t.world_data()[W_LAST_CODE], TC_GATED);
    let b = t.beat();
    assert!(custom(&t.advance(b).unwrap_err(), 6112), "MatchOver");
    t.arena_auth("end_sim").unwrap();
    t.crank(6000, true);
    assert_eq!(t.world_data()[W_LAST_CODE], TC_NOT_RUNNING);
    assert_eq!((t.match_data()[M_STATUS], t.match_data()[M_CHAMP]), (ST_COMPLETED, r.champion));
    if let Some((kind, trigger)) = r.drop {
        let q: Vec<_> = nat.drop_queue.iter().filter(|d| d.kind != 0).map(|d| (d.kind, d.tick)).collect();
        assert_eq!(q, vec![(kind, trigger)], "{}: one drop, telegraphed from the beat start", p.name);
    }
    let dir = root().join("programs/target/w3-preview");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{}.bin", p.name)), &dump.0).unwrap();
    let c = &r.cranks;
    println!(
        "{}: {} beats ({} RUSH), DONE at tick {}, champion slot {}, hash {:016x}, intents applied {}, AUTO {}; tx commit/reveal/advance {:?}, cranks landed {:?} (sum {}), CU-out resends by budget {:?}; CU max commit/reveal/advance {:?}, avg {:?}, crank max by budget {:?}, crank avg {}; drop {:?}; {:.1} s",
        p.name,
        r.beats,
        r.rush,
        r.ticks,
        r.champion,
        r.hash,
        r.set,
        r.auto,
        r.tx,
        c.landed,
        c.landed.iter().sum::<u64>(),
        c.fails,
        r.cu_max,
        [0, 1, 2].map(|k| r.cu_sum[k] / r.tx[k].max(1)),
        c.cu_max,
        c.cu_sum / c.landed.iter().sum::<u64>().max(1),
        r.drop,
        t0.elapsed().as_secs_f64()
    );
    assert!(c.cu_max.iter().all(|x| *x <= 1_400_000));
    (t, r)
}

/// R1 re-pin: the W2 pins (= `rush-sim split-check --intents --agents 12`, rush-core f2b9f68) reproduced by the
/// program: 12 agent seats, the split-check schedule, World at DONE (v1.1: the last gate) = tick, champion, hash.
#[test]
fn w2_pins_all_agent_league() {
    let pins: [(u64, u32, u8); 4] = [(1, 9_449, 1), (2, 4_684, 1), (3, 10_082, 9), (4, 8_742, 6)];
    let only = std::env::var("W3_PIN").ok().and_then(|v| v.parse::<u64>().ok());
    for (seed, ticks, champion) in pins {
        if only.is_some_and(|o| o != seed) {
            continue;
        }
        let name = ["", "w2-seed1", "w2-seed2", "w2-seed3", "w2-seed4"][seed as usize];
        let (t, r) = play(&Play { name, seed: seed32(seed), mask: 0xFFF, final_slots: None, sched: Sched::W2(seed), drop_kind: 0 });
        assert_eq!((r.ticks, r.champion), (ticks, champion), "seed {seed}: the W2 / rush-sim pin");
        if seed == 1 {
            assert_eq!(r.hash, 0x8ef9_a022_db9f_26a9, "seed 1: World hash at DONE (W2 SEED1_DONE_HASH)");
            // D-A1-1: twelve agent seats play the normal ladder
            let _ = t;
        }
    }
}

/// D-A1-1: `join_agent` × 12 + `set_league(0xFFF)` = targets [8, 5, 3, 1]; a mixed roster keeps the League ladder;
/// the smallest Arena roster (4 agent seats + 8 bots) starts and plays RUSH beats.
#[test]
fn rosters_twelve_mixed_and_four() {
    for (mask, want) in [(0xFFFu16, [8u8, 5, 3, 1]), (0x3F, rush_core::bots::intent::league_targets(6)), (0xF, rush_core::bots::intent::league_targets(4))] {
        let (mut t, seats) = T::gated(13, mask);
        assert_eq!(t.world().dir.targets, want, "targets for agent mask {mask:#x}");
        assert_eq!(u16at(&t.arena_data(), G_AGENTS), mask);
        to_first_rush_gate(&mut t);
        let (mut cm, mut f) = ([0u64; 4], 0);
        for _ in 0..3 {
            let b = t.beat();
            let elig = u16at(&t.arena_data(), G_ELIG);
            let mut salts = Vec::new();
            for s in 0..12u8 {
                if elig >> s & 1 == 1 {
                    salts.push((s, t.commit_for(&seats[s as usize], s, b, 0, -1)));
                }
            }
            for (s, salt) in salts {
                t.reveal(s, b, 0, -1, salt).unwrap();
            }
            t.advance(b).unwrap();
            t.run_to_gate(&mut cm, &mut f);
        }
    }
    println!("rosters: 12 agents [8, 5, 3, 1], 6 + 6 and 4 + 8 League ladders, RUSH beats run");
}

/// Phase 1 gate: a full 12-agent gated League match, random intents (some invalid, some reveals withheld), chain =
/// native at every gate; the dump is replayed by the gateway's preview engine (`scripts/w3-preview-check.sh`).
#[test]
fn gate_random_12_agent_league() {
    // seeds 1..=7 (with core's C1 bound, arena-cp 198ccd8; before it seed 7 stopped at tick 1,408, a tick no crank
    // could finish, and was left out: E7). W3_SEED=n for one.
    let seeds: Vec<u64> = match std::env::var("W3_SEED").ok().and_then(|v| v.parse::<u64>().ok()) {
        Some(s) => vec![s],
        None => (1..=7).collect(),
    };
    for seed in seeds {
        let name: &'static str = Box::leak(format!("random12-s{seed}").into_boxed_str());
        play(&Play { name, seed: seed32(seed), mask: 0xFFF, final_slots: None, sched: Sched::Random(seed), drop_kind: 0 });
    }
}

/// Phase 1 gate: a mixed roster (6 agent seats + 6 bots), random intents; and the W2 mixed pin (seed 1: 9,470, 1).
#[test]
fn gate_mixed_6_agents_6_bots() {
    play(&Play { name: "mixed6", seed: seed32(11), mask: 0x3F, final_slots: None, sched: Sched::Random(11), drop_kind: 0 });
    let (_, r) = play(&Play { name: "w2-mixed-seed1", seed: seed32(1), mask: 0x3F, final_slots: None, sched: Sched::W2(1), drop_kind: 0 });
    assert_eq!((r.ticks, r.champion), (9_470, 1), "W2 SPLIT_CHECK_6_SEED1");
}

/// Phase 1 gate + G-5: a gated `final_only` match (v1.1 `start_final`: 3 finalists, 12 agent seats) with a Chaos Drop
/// bought during a Final RUSH decision window: enters at the next beat's first tick, telegraphed (trigger = start + 1 +
/// TELEGRAPH), native replay equal at every gate, and it changes the match.
#[test]
fn gate_final_only_with_chaos_drop() {
    let base = Play { name: "final-drop", seed: seed32(8), mask: 0xFFF, final_slots: Some([2, 5, 9]), sched: Sched::Random(8), drop_kind: rush_core::drops::kind::LID_FRENZY };
    let (t, r) = play(&base);
    assert!(r.drop.is_some(), "a drop was bought");
    let md = t.match_data();
    for s in 0..12 {
        let st = md[M_SLOTS + 4 * s];
        if [2usize, 5, 9].contains(&s) {
            assert!(st == 1 || st == 3, "finalist {s} alive or out in round 4");
        } else {
            assert_eq!((st, md[M_SLOTS + 4 * s + 1]), (3, 3), "slot {s} eliminated in round 3");
        }
    }
    let (_, r0) = play(&Play { name: "final-nodrop", drop_kind: 0, ..base });
    assert_ne!(r.hash, r0.hash, "the drop changed the match");
    // the live rule: exactly three distinct slots
    let mut t = T::new();
    t.new_match([1; 32]);
    t.set_gate(1, 0).unwrap();
    t.join_agent(0, &Keypair::new().pubkey()).unwrap();
    assert!(t.start_final([0, 0, 1]).is_err(), "duplicate slot");
    assert!(t.start_final([0, 1, 12]).is_err(), "slot out of range");
}

/// harden #12 in gated mode: an aborted gated match never ticks (mid-beat and at the gate: NOT_RUNNING, World bytes
/// unchanged, the Match stays Aborted); `abort_arena` closes commit / reveal / advance (GateOff).
#[test]
fn aborted_gated_match_never_ticks() {
    let (mut t, seats) = T::gated(17, 0xFFF);
    to_first_rush_gate(&mut t);
    let b = t.beat();
    t.warp_past_deadline();
    t.advance(b).unwrap();
    t.crank(1000, true); // a slice: the tick may be mid-way
    t.abort_match().unwrap();
    let before = t.world_data();
    for budget in [6000u32, 1000] {
        t.crank(budget, true);
        let after = t.world_data();
        assert_eq!(after[W_LAST_CODE], TC_NOT_RUNNING, "aborted: NOT_RUNNING");
        assert_eq!(&after[W_WORLD..], &before[W_WORLD..], "World bytes unchanged");
        assert_eq!((u32at(&after, W_TICK), after[W_PART]), (u32at(&before, W_TICK), before[W_PART]));
    }
    assert_eq!(t.match_data()[M_STATUS], ST_ABORTED);
    assert_eq!(t.arena_data()[G_REACHED], 0, "the beat never reaches its gate");
    // the bridge pairs abort_match with abort_arena: the gated instructions close
    t.arena_auth("abort_arena").unwrap();
    let c = commitment(&t.arena, &t.m, 0, b + 1, 0, -1, &[1; 16]);
    assert!(custom(&t.commit(&seats[0], 0, b + 1, c).unwrap_err(), 6100));
    assert!(custom(&t.advance(b + 1).unwrap_err(), 6100));
    assert!(custom(&t.reveal(0, b + 1, 0, -1, [1; 16]).unwrap_err(), 6100));
    // at a gate too
    let (mut t, _) = T::gated(18, 0xFFF);
    t.abort_match().unwrap();
    let before = t.world_data();
    t.crank(6000, true);
    assert_eq!(t.world_data()[W_LAST_CODE], TC_NOT_RUNNING);
    assert_eq!(&t.world_data()[W_WORLD..], &before[W_WORLD..]);
    assert_eq!(t.match_data()[M_STATUS], ST_ABORTED);
}

/// doc 06 §9 additions: an invalid intent at advance plays AUTO (G-3); a human slot cannot take an agent seat.
#[test]
fn invalid_intent_auto_and_human_slot() {
    use rush_core::bots::intent::{intent_valid, Intent};
    let (mut t, seats) = T::gated(19, 0b11);
    to_first_rush_gate(&mut t);
    let wd = t.world();
    let b = t.beat();
    // an intent invalid for slot 0 in this mode (codes 1..=18, arg 0..=3)
    let bad = (1u8..=18).flat_map(|c| (0i8..=3).map(move |a| (c, a))).find(|&(c, a)| !intent_valid(&wd, 0, Intent::new(c, a))).expect("some invalid intent");
    let s0 = t.commit_for(&seats[0], 0, b, bad.0, bad.1);
    let s1 = t.commit_for(&seats[1], 1, b, 0, -1);
    t.reveal(0, b, bad.0, bad.1, s0).unwrap();
    t.reveal(1, b, 0, -1, s1).unwrap();
    t.advance(b).unwrap();
    let a = t.arena_data();
    assert_eq!(u16at(&a, G_AUTO) & 1, 1, "invalid intent → AUTO");
    assert_eq!(&a[G_INTENTS..G_INTENTS + 2], &[0, 0xFF]);
    // v1.2 (P8): a lobby with a human cannot switch to gated (and a gated lobby refuses humans: seat_rules,
    // humans_never_in_a_gated_match)
    let mut t = T::new();
    t.new_match([4; 32]);
    t.human_join(3).unwrap();
    assert!(custom(&t.set_gate(1, 0).unwrap_err(), 6113), "set_gate(GATED) with a human seated");
    println!("invalid intent {bad:?} → AUTO; set_gate(GATED) with a human → 6113");
}

/// Wire size of a legacy transaction (≤ 1,232 B): shortvec(signatures) + 64 × signatures + message.
fn tx_size(ixs: &[Instruction], payer: &Pubkey) -> usize {
    let m = Message::new(ixs, Some(payer));
    1 + 64 * m.header.num_required_signatures as usize + m.serialize().len()
}

/// Throughput (R2): several commits / reveals per transaction without any interface change. Commits need their seat
/// key as signer (packed while ≤ 1,232 B); reveals need only a payer (all 12 + advance_beat in one transaction?).
/// Applied intents equal the one-per-transaction rule.
#[test]
fn batched_commit_reveal_advance() {
    let (mut t, seats) = T::gated(21, 0xFFF);
    to_first_rush_gate(&mut t);
    let wd = t.world();
    let b = t.beat();
    let elig = u16at(&t.arena_data(), G_ELIG);
    assert_eq!(elig, 0xFFF);
    let mut rng = rush_core::vectors::Rng(21);
    let picks: Vec<(u8, i8, [u8; 16])> = (0..12).map(|s| {
        let it = rush_core::bots::intent::random_intent(&wd, s, &mut rng);
        (it.code, it.arg, Pubkey::new_unique().to_bytes()[..16].try_into().unwrap())
    }).collect();
    let commit_ix = |t: &T, s: usize| {
        let c = commitment(&t.arena, &t.m, s as u8, b, picks[s].0, picks[s].1, &picks[s].2);
        let mut data = d8("global", "commit_intent").to_vec();
        data.push(s as u8);
        data.extend_from_slice(&b.to_le_bytes());
        data.extend_from_slice(&c);
        Instruction { program_id: PID, accounts: vec![AccountMeta::new_readonly(seats[s].pubkey(), true), w(t.arena), w(t.inputs[s]), ro(PID)], data }
    };
    let reveal_ix = |t: &T, s: usize| {
        let mut data = d8("global", "reveal_intent").to_vec();
        data.push(s as u8);
        data.extend_from_slice(&b.to_le_bytes());
        data.push(picks[s].0);
        data.push(picks[s].1 as u8);
        data.extend_from_slice(&picks[s].2);
        Instruction { program_id: PID, accounts: vec![AccountMeta::new_readonly(t.auth.pubkey(), true), w(t.arena), w(t.inputs[s])], data }
    };
    let single = [tx_size(&[commit_ix(&t, 0)], &seats[0].pubkey()), tx_size(&[reveal_ix(&t, 0)], &t.auth.pubkey())];
    // greedy packing of commits (payer = the first seat of each batch)
    let mut batches: Vec<Vec<usize>> = vec![vec![]];
    for s in 0..12 {
        let mut cand = batches.last().unwrap().clone();
        cand.push(s);
        let ixs: Vec<_> = cand.iter().map(|&k| commit_ix(&t, k)).collect();
        if tx_size(&ixs, &seats[cand[0]].pubkey()) <= 1232 {
            *batches.last_mut().unwrap() = cand;
        } else {
            batches.push(vec![s]);
        }
    }
    let mut commit_sizes = Vec::new();
    let mut commit_cu = Vec::new();
    for bt in &batches {
        let ixs: Vec<_> = bt.iter().map(|&k| commit_ix(&t, k)).collect();
        commit_sizes.push(tx_size(&ixs, &seats[bt[0]].pubkey()));
        let signers: Vec<Keypair> = bt.iter().map(|&k| seats[k].insecure_clone()).collect();
        let refs: Vec<&Keypair> = signers.iter().collect();
        commit_cu.push(t.send(&ixs, &refs).unwrap().0);
    }
    // all 12 reveals (+ advance_beat when it fits) in one transaction
    let reveals: Vec<_> = (0..12).map(|s| reveal_ix(&t, s)).collect();
    let mut adv_data = d8("global", "advance_beat").to_vec();
    adv_data.extend_from_slice(&b.to_le_bytes());
    let mut am = vec![AccountMeta::new_readonly(t.auth.pubkey(), true), w(t.arena), ro(t.world)];
    am.extend(t.maps.iter().map(|k| ro(*k)));
    am.extend(t.inputs.iter().map(|k| ro(*k)));
    am.push(ro(t.dq_key()));
    let adv = Instruction { program_id: PID, accounts: am, data: adv_data };
    let reveal_size = tx_size(&reveals, &t.auth.pubkey());
    let mut with_adv = reveals.clone();
    with_adv.push(adv.clone());
    let both_size = tx_size(&with_adv, &t.auth.pubkey());
    let a = t.auth.insecure_clone();
    let (reveal_cu, adv_cu) = if both_size <= 1232 {
        (t.send(&with_adv, &[&a]).unwrap().0, 0)
    } else {
        let rc = t.send(&reveals, &[&a]).unwrap().0;
        (rc, t.send(&[adv], &[&a]).unwrap().0)
    };
    let mut revealed = [None; 12];
    for s in 0..12 {
        revealed[s] = Some((picks[s].0, picks[s].1));
    }
    let (cur, live, auto) = native_intents(&wd, 0xFFF, &revealed);
    let ad = t.arena_data();
    assert_eq!(&ad[G_INTENTS..G_INTENTS + 24], cur.as_flattened(), "batched = one-per-transaction semantics");
    assert_eq!((u16at(&ad, G_LIVE), u16at(&ad, G_AUTO)), (live, auto));
    assert_eq!(u32at(&ad, G_BEAT), b + 1);
    let crank_size = tx_size(&[Instruction { program_id: PID, accounts: t.tick_metas(true), data: d8("global", "crank").iter().chain(&6000u32.to_le_bytes()).copied().collect() }], &t.auth.pubkey());
    println!(
        "tx sizes: single commit {} B, single reveal {} B, crank {} B; commits packed {:?} per tx, sizes {:?}, CU {:?}; 12 reveals in one tx {} B ({} CU); 12 reveals + advance {} B ({}); advance CU {}",
        single[0],
        single[1],
        crank_size,
        batches.iter().map(|b| b.len()).collect::<Vec<_>>(),
        commit_sizes,
        commit_cu,
        reveal_size,
        reveal_cu,
        both_size,
        if both_size <= 1232 { "fits: sent together" } else { "too big: sent apart" },
        adv_cu
    );
    assert!(reveal_size <= 1232);
}

/// Offline: the stalled tick saved by `stall_probe` (W3_STALL=<file>). Times slot `W3_SLOT`'s bot brain with its
/// intent and with every other intent code, then loops it (W3_LOOP) so a profiler can see the hot path.
#[test]
#[ignore = "diagnostic, not a pass: needs W3_STALL=<file> (run with --ignored)"]
fn stall_replay() {
    use rush_core::bots::intent::Intent;
    use rush_core::world::BOT_WORK;
    let Ok(file) = std::env::var("W3_STALL") else { return };
    let f = std::fs::read(file).unwrap();
    let (bytes, intents) = f.split_at(f.len() - 24);
    let slot: usize = std::env::var("W3_SLOT").map(|s| s.parse().unwrap()).unwrap_or(5);
    let t = T::new();
    let run = |code: Option<[u8; 2]>, n: u32| -> (std::time::Duration, u32) {
        let mut tot = std::time::Duration::ZERO;
        let mut work = 0;
        for _ in 0..n {
            let mut w: Box<World> = Box::new(unsafe { std::mem::zeroed() });
            assert!(w.load_from(bytes));
            for s in 0..12 {
                w.intents[s] = Intent::from_bytes([intents[2 * s], intents[2 * s + 1]]);
            }
            if let Some(c) = code {
                w.intents[slot] = Intent::from_bytes(c);
            }
            let id = if w.round_index >= 1 { w.map_key } else { rush_core::deal::LOBBY };
            let v = MapView::new(&t.blobs[if (id as usize) < 4 { id as usize } else { 4 }]).unwrap();
            let mut ev = rush_core::world::StepEvents::default();
            let mut h = Sha;
            w.tick += 1;
            let tick = w.tick;
            rush_core::rules::director::before_tick(&mut w, &v, tick, &mut h, &mut ev);
            let cfg = w.motor_config(&rush_core::config::MovementParams::default());
            let mut sc = rush_core::collide::Scene::new(v);
            rush_core::world::pose_scene_into(&mut sc, &w, &v, &cfg, tick);
            rush_core::rules::begin_tick(&mut w, &v, tick, &mut ev);
            sc.work_cap.set(BOT_WORK);
            let c = std::time::Instant::now();
            let _ = rush_core::bots::bot_input(slot, &mut w, &v, &sc);
            tot += c.elapsed();
            work = sc.work.get();
        }
        (tot / n, work)
    };
    println!("slot {slot} as saved {:?}: {:?}", [intents[2 * slot], intents[2 * slot + 1]], run(None, 20));
    for c in [[0u8, 255], [1, 0], [1, 1], [1, 2], [1, 3], [4, 255], [5, 255]] {
        println!("slot {slot} intent {c:?}: {:?}", run(Some(c), 20));
    }
    if let Ok(n) = std::env::var("W3_LOOP") {
        let n: u32 = n.parse().unwrap();
        println!("loop {n}: {:?}", run(None, n));
    }
}

/// Offline scan (W3_SCAN=<seeds>): native League matches at budget 1000, timing every `step_slice` call, to see how
/// often one slice is heavy enough (> W3_SCAN_US µs natively, default 40 ≈ 1M CU) that no crank can finish it.
/// Two rosters per seed: all bots (the live game) and 12 agent seats on AUTO (gated, tier GOOD).
#[test]
#[ignore = "diagnostic, not a pass: needs W3_SCAN=<seeds> (run with --ignored)"]
fn heavy_slice_scan() {
    let Ok(n) = std::env::var("W3_SCAN") else { return };
    let n: u64 = n.parse().unwrap();
    let lim: u128 = std::env::var("W3_SCAN_US").map(|s| s.parse().unwrap()).unwrap_or(40);
    let t = T::new();
    let params = rush_core::config::MovementParams::default();
    for (name, mask) in [("bots", 0u16), ("agents-auto", 0xFFF)] {
        let mut hit_seeds = 0;
        for seed in 1..=n {
            let mut w = native_start_cfg(&t, seed32(seed), mask, None);
            let mut h = Sha;
            let mut heavy = Vec::new();
            let mut max = (0u128, 0u32);
            while w.dir.phase < rush_core::rules::director::phase::DONE && w.tick < 30_000 {
                if let Some(id) = rush_core::rules::director::needs_map(&w) {
                    let v = MapView::new(&t.blobs[if (id as usize) < 4 { id as usize } else { 4 }]).unwrap();
                    rush_core::rules::director::load_round(&mut w, &v, &mut h);
                }
                let id = if w.round_index >= 1 { w.map_key } else { rush_core::deal::LOBBY };
                let v = MapView::new(&t.blobs[if (id as usize) < 4 { id as usize } else { 4 }]).unwrap();
                let mut ev = rush_core::world::StepEvents::default();
                let mut from = 0u8;
                loop {
                    let mut sc = rush_core::collide::Scene::new(v);
                    let before = world_bytes(&w);
                    let c = std::time::Instant::now();
                    let f0 = from;
                    from = rush_core::world::step_slice(&mut w, &[None; 12], &v, &params, &mut h, &mut ev, &mut sc, from, 1000);
                    let mut us = c.elapsed().as_micros();
                    if us > lim {
                        // re-time on copies (min of 3) so a preempted slice on a busy machine is not counted
                        for _ in 0..3 {
                            let mut w2 = native_start_cfg(&t, seed32(seed), mask, None);
                            assert!(w2.load_from(&before));
                            w2.intents = w.intents;
                            let mut sc2 = rush_core::collide::Scene::new(v);
                            let mut ev2 = rush_core::world::StepEvents::default();
                            let c = std::time::Instant::now();
                            rush_core::world::step_slice(&mut w2, &[None; 12], &v, &params, &mut h, &mut ev2, &mut sc2, f0, 1000);
                            us = us.min(c.elapsed().as_micros());
                        }
                    }
                    if us > max.0 {
                        max = (us, w.tick);
                    }
                    if us > lim {
                        heavy.push((w.tick, f0, us, w.round.mode));
                    }
                    if from == 0 {
                        break;
                    }
                }
            }
            if !heavy.is_empty() {
                hit_seeds += 1;
            }
            println!("{name} seed {seed}: DONE tick {} max slice {}µs @ {}; heavy {} {:?}", w.tick, max.0, max.1, heavy.len(), &heavy[..heavy.len().min(4)]);
        }
        println!("{name}: {hit_seeds}/{n} seeds with a slice > {lim}µs");
    }
}

// ================================================================== Phase 2: program-gated.md v1.2 fixes (P1–P8)

const G_OVER: usize = GATE + 128;
const A_HUMAN_MASK: usize = 1412;
const TC_BAD_ACCOUNTS: u8 = 3;

impl T {
    /// A human `join_lobby` on `slot` (a fresh funded wallet).
    fn human_join(&mut self, slot: u8) -> Result<(u64, Vec<String>), String> {
        let human = Keypair::new();
        self.svm.airdrop(&human.pubkey(), 1_000_000_000).unwrap();
        let mut data = d8("global", "join_lobby").to_vec();
        data.extend_from_slice(&[slot, 0]);
        data.extend_from_slice(human.pubkey().as_ref());
        let ix = Instruction { program_id: PID, accounts: vec![AccountMeta::new_readonly(human.pubkey(), true), w(self.arena), w(self.inputs[slot as usize]), ro(PID)], data };
        self.send(&[ix], &[&human])
    }

    fn crank_ix(&self, budget: u32, metas: Vec<AccountMeta>) -> Instruction {
        let mut data = d8("global", "crank").to_vec();
        data.extend_from_slice(&budget.to_le_bytes());
        Instruction { program_id: PID, accounts: metas, data }
    }

    /// `advance_beat` with the trailing DropQueue slot chosen by the caller (`None` = left out).
    fn advance_with(&mut self, beat: u32, dq: Option<Pubkey>) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "advance_beat").to_vec();
        data.extend_from_slice(&beat.to_le_bytes());
        let auth = self.auth.pubkey();
        let mut metas = vec![ro(auth), w(self.arena), ro(self.world)];
        metas.extend(self.maps.iter().map(|k| ro(*k)));
        metas.extend(self.inputs.iter().map(|k| ro(*k)));
        if let Some(k) = dq {
            metas.push(ro(k));
        }
        self.auth_ix(data, metas)
    }

    /// One landed crank with the keeper's ladder (6000 → 4500 → 2250 → 1000 on a CU failure).
    fn crank_ladder(&mut self) -> (u64, Vec<String>) {
        for b in [6000u32, 4500, 2250, 1000] {
            let ix = self.crank_ix(b, self.tick_metas(true));
            let a = self.auth.insecure_clone();
            if let Ok(r) = self.send(&[ix], &[&a]) {
                return r;
            }
        }
        panic!("crank fails at every budget");
    }
}

/// P1 / P2 / P3 / P6 (after DONE) in one `final_only` match with a Chaos Drop:
/// - P2: `advance_beat` without the DropQueue, or with another key in its place, is refused (`BadDropQueue` 6114);
/// - P1: at the beat's first tick, with a purchase inside `drop_cut` not yet in the World, a crank without the
///   DropQueue is a no-op (BAD_ACCOUNTS, World bytes unchanged), so the purchase cannot be skipped;
/// - P3: before **every** crank of the match a crank with a read-only Match is a no-op (BAD_ACCOUNTS, World unchanged),
///   including the DONE tick; the Match ends Completed (mirrored by the writable crank);
/// - P6: after DONE, commit / reveal / advance are `MatchOver` (6112) and `over` = DONE.
#[test]
fn v12_drops_need_the_drop_queue_and_a_writable_match() {
    let mut t = T::new();
    t.create_dealt(seed32(8));
    t.open_lobby();
    let buyer = t.econ_setup();
    t.set_gate(1, 0).unwrap();
    let seats: Vec<Keypair> = (0..12).map(|_| Keypair::new()).collect();
    for s in 0..12u8 {
        t.svm.airdrop(&seats[s as usize].pubkey(), 1_000_000_000).unwrap();
        t.join_agent(s, &seats[s as usize].pubkey()).unwrap();
    }
    t.start_final([2, 5, 9]).unwrap();
    // P3 on the other accounts once: a read-only EventLog / World is refused too
    t.advance(0).unwrap();
    let before = t.world_data();
    let mut m = t.tick_metas(true);
    m[2] = ro(t.evlog);
    let a = t.auth.insecure_clone();
    t.send(&[t.crank_ix(6000, m)], &[&a]).unwrap();
    assert_eq!((t.world_data()[W_LAST_CODE], &t.world_data()[W_WORLD..]), (TC_BAD_ACCOUNTS, &before[W_WORLD..]), "read-only EventLog");
    let mut m = t.tick_metas(true);
    m[1] = ro(t.world);
    t.send(&[t.crank_ix(6000, m)], &[&a]).unwrap();
    assert_eq!(&t.world_data()[W_WORLD..], &before[W_WORLD..], "read-only World");
    let (mut bought, mut p1_checked, mut ro_refused, mut beats, mut pending) = (false, false, 0u32, 0u32, false);
    loop {
        // crank to the gate; a read-only-Match crank first, every time
        while !t.reached() {
            let before = t.world_data();
            let mut m = t.tick_metas(true);
            m[3] = ro(t.m);
            t.send(&[t.crank_ix(6000, m)], &[&a]).unwrap();
            let after = t.world_data();
            assert_eq!((after[W_LAST_CODE], &after[W_WORLD..], after[W_PART]), (TC_BAD_ACCOUNTS, &before[W_WORLD..], before[W_PART]), "P3: read-only Match");
            ro_refused += 1;
            t.crank_ladder();
        }
        beats += 1;
        if t.world_data()[W_PHASE] >= DP_DONE {
            break;
        }
        let b = t.beat();
        let rush = t.world().round.phase == rush_core::rules::phase::RUSH;
        let mut just = false;
        if rush && !bought && t.buy_drop(&buyer, rush_core::drops::kind::LID_FRENZY).is_ok() {
            bought = true;
            just = true;
        }
        if rush {
            t.warp_past_deadline();
        }
        if just {
            assert!(custom(&t.advance_with(b, None).unwrap_err(), 6114), "P2: DropQueue left out");
            assert!(custom(&t.advance_with(b, Some(Pubkey::new_unique())).unwrap_err(), 6114), "P2: another key");
            assert!(custom(&t.advance_with(b, Some(t.evlog)).unwrap_err(), 6114), "P2: a program account that is not the PDA");
        }
        t.advance(b).unwrap();
        if just {
            // CP-07: announced now (drop_next), not cut: the World takes nothing at this beat's first tick
            assert_eq!((t.arena_data()[G_DROP_CUT], t.arena_data()[G_DROP_NEXT]), (0, 1), "announced, not cut");
            t.crank_ladder();
            assert_eq!(rush_core::drops::queued(&t.world().drop_queue), 0, "nothing enters one beat early");
            pending = true;
            continue;
        }
        if pending {
            pending = false;
            assert_eq!(t.arena_data()[G_DROP_CUT], 1, "the cut took the purchase one beat later");
            assert_eq!(rush_core::drops::queued(&t.world().drop_queue), 0);
            let saved = t.dq.take();
            let before = t.world_data();
            t.crank(6000, true);
            assert_eq!((t.world_data()[W_LAST_CODE], &t.world_data()[W_WORLD..]), (TC_BAD_ACCOUNTS, &before[W_WORLD..]), "P1: no DropQueue at the beat's first tick");
            t.dq = saved;
            t.crank_ladder();
            p1_checked = true;
        }
    }
    assert!(bought && p1_checked, "a drop was bought, cut one beat later and the P1 crank checked");
    assert_eq!(rush_core::drops::queued(&t.world().drop_queue), 1, "the purchase entered the World");
    let md = t.match_data();
    assert_eq!(md[M_STATUS], ST_COMPLETED, "the writable crank mirrored DONE");
    let a = t.arena_data();
    assert_eq!(a[G_OVER], 1, "over = DONE");
    let b = t.beat();
    let s = (0..12u8).find(|s| u16at(&a, G_ELIG) >> s & 1 == 1).unwrap();
    let c = commitment(&t.arena, &t.m, s, b, 0, -1, &[5; 16]);
    assert!(custom(&t.commit(&seats[s as usize], s, b, c).unwrap_err(), 6112), "P6: commit after DONE");
    assert!(custom(&t.reveal(s, b, 0, -1, [5; 16]).unwrap_err(), 6112), "P6: reveal after DONE");
    assert!(custom(&t.advance(b).unwrap_err(), 6112), "advance after DONE");
    println!("v1.2 P1/P2/P3/P6: {beats} gates, {ro_refused} read-only-Match cranks refused (incl. the DONE tick)");
}

/// P4: the decision window is extended at the gate. A beat whose cranking outlasts the next beat's window (a long
/// Skill beat) still leaves the full window after the gate, and a transaction bundling crank-to-gate + advance never
/// lands (it would have forced every live seat to AUTO).
#[test]
fn v12_deadline_runs_from_the_gate() {
    let (mut t, seats) = T::gated(23, 0xFFF);
    to_first_rush_gate(&mut t);
    let b = t.beat();
    t.warp_past_deadline();
    t.advance(b).unwrap();
    let win = u32at(&t.arena_data(), G_WINDOW) as u64;
    let d_adv = u64at(&t.arena_data(), G_DEADLINE);
    // the beat takes longer than the window: the clock passes beat b+1's advance-time deadline mid-beat
    t.svm.warp_to_slot(d_adv + 5);
    let a = t.auth.insecure_clone();
    let (mut bundled_landed, mut tries) = (0u32, 0u32);
    while !t.reached() {
        let mut data = d8("global", "advance_beat").to_vec();
        data.extend_from_slice(&(b + 1).to_le_bytes());
        let mut am = vec![AccountMeta::new_readonly(a.pubkey(), true), w(t.arena), ro(t.world)];
        am.extend(t.maps.iter().map(|k| ro(*k)));
        am.extend(t.inputs.iter().map(|k| ro(*k)));
        am.push(ro(t.dq_key()));
        let bundle = [t.crank_ix(4500, t.tick_metas(true)), Instruction { program_id: PID, accounts: am, data }];
        tries += 1;
        if t.send(&bundle, &[&a]).is_ok() {
            bundled_landed += 1;
            break;
        }
        t.crank_ladder();
    }
    assert_eq!(bundled_landed, 0, "crank-to-gate + advance never lands while live seats have not revealed");
    let g = t.arena_data();
    let now = t.slot_now();
    assert_eq!(t.world().round.phase, rush_core::rules::phase::RUSH, "the next beat is a RUSH decision");
    assert!(u64at(&g, G_DEADLINE) >= now + win, "full window after the gate: deadline {} now {now} window {win}", u64at(&g, G_DEADLINE));
    // the window is really open: a seat commits, and advance waits for the reveals
    let s = (0..12u8).find(|s| u16at(&g, G_ELIG) >> s & 1 == 1).unwrap();
    t.commit_for(&seats[s as usize], s, b + 1, 0, -1);
    assert!(custom(&t.advance(b + 1).unwrap_err(), 6111), "DecisionOpen, not AUTO");
    println!("P4: deadline at advance {d_adv}, warped to {}, after the gate {} (now {now}, window {win}); {tries} bundled attempts refused", d_adv + 5, u64at(&g, G_DEADLINE));
}

/// P5: a new match never sees an old intent record, even when open_lobby is not passed that seat's InputBuf
/// (join_agent clears the seat's ring).
#[test]
fn v12_no_old_intent_record_in_a_new_match() {
    let (mut t, seats) = T::gated(24, 0b11);
    let s0 = t.commit_for(&seats[0], 0, 0, 0, -1);
    t.commit_for(&seats[1], 1, 0, 0, -1);
    t.reveal(0, 0, 0, -1, s0).unwrap();
    t.arena_auth("abort_arena").unwrap();
    // the next match; open_lobby without slot 0's InputBuf
    t.create_dealt([25; 32]);
    let (m, auth) = (t.m, t.auth.pubkey());
    let mut data = d8("global", "open_lobby").to_vec();
    data.extend_from_slice(m.as_ref());
    let mut metas = vec![ro(auth), w(t.arena), ro(t.world)];
    metas.extend(t.inputs[1..].iter().map(|k| w(*k)));
    t.auth_ix(data, metas).unwrap();
    let ring = |t: &T| t.svm.get_account(&t.inputs[0]).unwrap().data[RING..RING + 320].to_vec();
    assert_eq!(ring(&t)[38], 2, "the old record (beat 0, revealed) is still there before join_agent");
    let seats2: Vec<Keypair> = (0..2).map(|_| Keypair::new()).collect();
    for k in &seats2 {
        t.svm.airdrop(&k.pubkey(), 1_000_000_000).unwrap();
    }
    t.join_agent(0, &seats2[0].pubkey()).unwrap();
    t.join_agent(1, &seats2[1].pubkey()).unwrap();
    assert!(ring(&t).iter().all(|&x| x == 0), "join_agent cleared the ring");
    t.start_sim().unwrap();
    // beat 0 of the new match: the seat commits (v1.1: AlreadyCommitted from the old record)
    t.commit_for(&seats2[0], 0, 0, 0, -1);
    println!("P5: old record cleared at join_agent; beat-0 commit of the new match lands");
}

/// P6 (abort): one crank after `abort_match` closes commit / reveal / advance (MatchOver 6112), even before
/// `abort_arena`.
#[test]
fn v12_nothing_after_abort_match() {
    let (mut t, seats) = T::gated(26, 0xFFF);
    to_first_rush_gate(&mut t);
    let b = t.beat();
    let salt = t.commit_for(&seats[0], 0, b, 0, -1);
    t.abort_match().unwrap();
    t.crank(6000, true);
    assert_eq!(t.world_data()[W_LAST_CODE], TC_NOT_RUNNING);
    assert_eq!(t.arena_data()[G_OVER], 2, "over = ABORTED");
    let c = commitment(&t.arena, &t.m, 1, b, 0, -1, &[6; 16]);
    assert!(custom(&t.commit(&seats[1], 1, b, c).unwrap_err(), 6112), "commit");
    assert!(custom(&t.reveal(0, b, 0, -1, salt).unwrap_err(), 6112), "reveal");
    t.warp_past_deadline();
    assert!(custom(&t.advance(b).unwrap_err(), 6112), "advance");
}

/// P7: set_gate(REALTIME) is refused while agents hold seats; open_lobby clears them, then it is allowed.
#[test]
fn v12_no_realtime_switch_with_agents_seated() {
    let mut t = T::new();
    t.new_match([27; 32]);
    t.set_gate(1, 0).unwrap();
    t.join_agent(0, &Keypair::new().pubkey()).unwrap();
    assert!(custom(&t.set_gate(0, 0).unwrap_err(), 6113), "agents seated");
    t.set_gate(1, 5_000).unwrap(); // gated → gated (another window) stays allowed
    t.open_lobby();
    t.set_gate(0, 0).unwrap();
    assert_eq!(t.arena_data()[G_MODE], 0);
    t.human_join(0).unwrap(); // a human may take the former agent slot
}

/// P8: no human in a gated match: join_lobby in a gated arena is refused, set_gate(GATED) with a human seated is
/// refused, and the gated start refuses any human_mask (patched in, as no instruction can reach that state now).
#[test]
fn v12_humans_never_in_a_gated_match() {
    let mut t = T::new();
    t.new_match([28; 32]);
    t.set_gate(1, 0).unwrap();
    for s in [0u8, 5, 11] {
        assert!(custom(&t.human_join(s).unwrap_err(), 6113), "join_lobby slot {s} in a gated arena");
    }
    t.join_agent(0, &Keypair::new().pubkey()).unwrap();
    let mut acc = t.svm.get_account(&t.arena).unwrap();
    acc.data[A_HUMAN_MASK..A_HUMAN_MASK + 2].copy_from_slice(&(1u16 << 4).to_le_bytes());
    t.svm.set_account(t.arena, acc).unwrap();
    assert!(custom(&t.start_sim().unwrap_err(), 6113), "gated start with a human");
    assert!(custom(&t.start_final([0, 1, 2]).unwrap_err(), 6113), "gated final_only start with a human");
}

/// P6 (abort procedure, interface §5): `abort_match` + `abort_arena` in one transaction leave no window: right after
/// it commit / reveal / advance fail `GateOff` (6100) and a crank is a no-op `NOT_RUNNING` (World unchanged).
#[test]
fn v12_abort_in_one_transaction() {
    let (mut t, seats) = T::gated(29, 0xFFF);
    to_first_rush_gate(&mut t);
    let b = t.beat();
    let salt = t.commit_for(&seats[0], 0, b, 0, -1);
    let (a, c, m, ar, wd) = (t.auth.pubkey(), t.config, t.m, t.arena, t.world);
    let signer = AccountMeta::new_readonly(a, true);
    let mut am = d8("global", "abort_match").to_vec();
    am.push(1);
    let ixs = [
        Instruction { program_id: PID, accounts: vec![signer.clone(), ro(c), w(m)], data: am },
        Instruction { program_id: PID, accounts: vec![signer, w(ar), ro(wd)], data: d8("global", "abort_arena").to_vec() },
    ];
    let k = t.auth.insecure_clone();
    t.send(&ixs, &[&k]).unwrap();
    assert_eq!(t.arena_data()[G_OVER], 2, "abort_arena set over = ABORTED (no crank needed)");
    let cm = commitment(&t.arena, &t.m, 1, b, 0, -1, &[6; 16]);
    assert!(custom(&t.commit(&seats[1], 1, b, cm).unwrap_err(), 6100), "commit");
    assert!(custom(&t.reveal(0, b, 0, -1, salt).unwrap_err(), 6100), "reveal");
    t.warp_past_deadline();
    assert!(custom(&t.advance(b).unwrap_err(), 6100), "advance");
    let before = t.world_data();
    t.crank(6000, true);
    let after = t.world_data();
    assert_eq!((after[W_LAST_CODE], &after[W_WORLD..]), (TC_NOT_RUNNING, &before[W_WORLD..]), "crank: NOT_RUNNING");
    // the bridge's variant [abort_match, crank, abort_arena] in one transaction gives the same state
    let (mut u, useats) = T::gated(29, 0xFFF);
    to_first_rush_gate(&mut u);
    let ub = u.beat();
    u.commit_for(&useats[0], 0, ub, 0, -1);
    let (a, c, m, ar, wd) = (u.auth.pubkey(), u.config, u.m, u.arena, u.world);
    let signer = AccountMeta::new_readonly(a, true);
    let mut am = d8("global", "abort_match").to_vec();
    am.push(1);
    let mut cd = d8("global", "crank").to_vec();
    cd.extend_from_slice(&6000u32.to_le_bytes());
    let ixs = [
        Instruction { program_id: PID, accounts: vec![signer.clone(), ro(c), w(m)], data: am },
        Instruction { program_id: PID, accounts: u.tick_metas(true), data: cd },
        Instruction { program_id: PID, accounts: vec![signer, w(ar), ro(wd)], data: d8("global", "abort_arena").to_vec() },
    ];
    let k = u.auth.insecure_clone();
    let (cu, _) = u.send(&ixs, &[&k]).unwrap();
    assert_eq!((u.arena_data()[G_OVER], u.world_data()[W_LAST_CODE]), (2, TC_NOT_RUNNING), "crank-in-the-middle: over = 2");
    println!("abort tx [abort_match, crank, abort_arena]: {cu} CU, {} B", tx_size(&ixs, &u.auth.pubkey()));
}

/// CP-01 (P5 ruling): a stale intent ring on a seat that never joined the new match changes nothing. Match 1 has agents
/// 0 + 1, slot 1 commits and reveals beat 0; match 2 opens without slot 1's InputBuf (its ring and owner stay) and seats
/// only slot 0. Slot 1 is a bot: its old seat key cannot commit (NotAgentSeat), its old record cannot be revealed
/// (AlreadyRevealed) and never enters `cur_intents` / `live_mask`; and the World at every gate of match 2 is byte-equal
/// to the same match (same seed, same agent mask) on a fresh arena with clean rings.
#[test]
fn v12_stale_ring_on_a_seat_that_never_joined() {
    let (mut t, seats) = T::gated(30, 0b11);
    t.commit_for(&seats[0], 0, 0, 0, -1);
    let s1 = t.commit_for(&seats[1], 1, 0, 0, -1);
    t.reveal(1, 0, 0, -1, s1).unwrap();
    t.arena_auth("abort_arena").unwrap();
    // match 2: open_lobby without slot 1's InputBuf, only slot 0 joins
    t.create_dealt([31; 32]);
    let (m, auth) = (t.m, t.auth.pubkey());
    let mut data = d8("global", "open_lobby").to_vec();
    data.extend_from_slice(m.as_ref());
    let mut metas = vec![ro(auth), w(t.arena), ro(t.world)];
    metas.extend(t.inputs.iter().enumerate().filter(|(s, _)| *s != 1).map(|(_, k)| w(*k)));
    t.auth_ix(data, metas).unwrap();
    let stale = t.svm.get_account(&t.inputs[1]).unwrap().data[RING..RING + 40].to_vec();
    assert_eq!((u32at(&stale, 0), stale[38]), (0, 2), "slot 1 keeps its old revealed beat-0 record");
    let k0 = Keypair::new();
    t.svm.airdrop(&k0.pubkey(), 1_000_000_000).unwrap();
    t.join_agent(0, &k0.pubkey()).unwrap();
    t.start_sim().unwrap();
    assert_eq!(u16at(&t.arena_data(), G_AGENTS), 1, "only slot 0 is an agent");
    let c = commitment(&t.arena, &t.m, 1, 0, 0, -1, &[9; 16]);
    assert!(custom(&t.commit(&seats[1], 1, 0, c).unwrap_err(), 6102), "slot 1's old seat key: NotAgentSeat");
    t.commit_for(&k0, 0, 0, 0, -1);
    assert!(custom(&t.reveal(1, 0, 0, -1, s1).unwrap_err(), 6109), "the old record cannot be revealed again");
    // the reference: the same match (seed 31, agent slot 0) on a fresh arena
    let mut r = T::new();
    r.new_match([31; 32]);
    r.set_gate(1, 0).unwrap();
    let r0 = Keypair::new();
    r.svm.airdrop(&r0.pubkey(), 1_000_000_000).unwrap();
    r.join_agent(0, &r0.pubkey()).unwrap();
    r.start_sim().unwrap();
    r.commit_for(&r0, 0, 0, 0, -1);
    assert_eq!(&t.world_data()[W_WORLD..], &r.world_data()[W_WORLD..], "same start World");
    let (mut cu, mut f) = ([0u64; 4], 0);
    let (mut gates, mut rush) = (0u32, 0u32);
    while gates < 60 && t.world_data()[W_PHASE] < DP_DONE {
        let b = t.beat();
        for x in [&mut t, &mut r] {
            if x.world().round.phase == rush_core::rules::phase::RUSH {
                x.warp_past_deadline();
            }
            x.advance(b).unwrap();
        }
        let g = t.arena_data();
        assert_eq!(u16at(&g, G_LIVE) & 0b10, 0, "slot 1 is never live");
        assert_eq!(&g[G_INTENTS + 2..G_INTENTS + 4], &[0u8, 0xFF], "slot 1 plays its bot (AUTO)");
        assert_eq!(&g[G_INTENTS..G_INTENTS + 24], &r.arena_data()[G_INTENTS..G_INTENTS + 24], "same intents");
        if u16at(&g, G_LIVE) != 0 {
            rush += 1;
        }
        t.run_to_gate(&mut cu, &mut f);
        r.run_to_gate(&mut cu, &mut f);
        gates += 1;
        assert_eq!(&t.world_data()[W_WORLD..], &r.world_data()[W_WORLD..], "World at gate {gates}");
    }
    assert!(rush > 0, "RUSH beats were played");
    println!("CP-01: stale slot-1 record ignored; {gates} gates ({rush} RUSH) byte-equal to a clean arena");
}

/// Bridge question (D, v1.2 §5): the World at every gate does not depend on the crank budgets. Two arenas play the same
/// `final_only` match (12 agents, every seat AUTO): one with the keeper's ladder (6000 first), one with the bridge's
/// unique-signature budgets `b − (nonce % 32)` from a pseudo-random rung (so values below 1000 too, which the program
/// clamps to `SLICE_WORK` = 1000; above 6000 it clamps to 6000). Equal World bytes and gate tick at every gate.
#[test]
fn v12_gate_world_independent_of_crank_budgets() {
    let start = |seed: [u8; 32]| {
        let mut t = T::new();
        t.new_match(seed);
        t.set_gate(1, 0).unwrap();
        for s in 0..12u8 {
            t.join_agent(s, &Keypair::new().pubkey()).unwrap();
        }
        t.start_final([2, 5, 9]).unwrap();
        t
    };
    let (mut a, mut b) = (start(seed32(41)), start(seed32(41)));
    assert_eq!(&a.world_data()[W_WORLD..], &b.world_data()[W_WORLD..]);
    let (mut nonce, mut x, mut gates, mut low) = (0u64, 0x9E37_79B9_7F4A_7C15u64, 0u32, 0u32);
    loop {
        while !a.reached() {
            a.crank_ladder();
        }
        while !b.reached() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let rung = [6000u32, 4500, 2250, 1000][(x % 4) as usize];
            let mut sent = false;
            for r in [rung, 2250, 1000] {
                let budget = r - (nonce % 32) as u32;
                nonce += 1;
                low += (budget < 1000) as u32;
                let ix = b.crank_ix(budget, b.tick_metas(true));
                let k = b.auth.insecure_clone();
                if b.send(&[ix], &[&k]).is_ok() {
                    sent = true;
                    break;
                }
            }
            assert!(sent, "a crank landed");
        }
        gates += 1;
        assert_eq!(&a.world_data()[W_WORLD..], &b.world_data()[W_WORLD..], "World at gate {gates}");
        assert_eq!(u32at(&a.arena_data(), G_GATE_TICK), u32at(&b.arena_data(), G_GATE_TICK));
        if a.world_data()[W_PHASE] >= DP_DONE {
            break;
        }
        let beat = a.beat();
        for t in [&mut a, &mut b] {
            if t.world().round.phase == rush_core::rules::phase::RUSH {
                t.warp_past_deadline();
            }
            t.advance(beat).unwrap();
        }
    }
    assert!(low > 0, "budgets below 1000 were sent");
    println!("budget independence: {gates} gates equal; {nonce} bridge-style cranks sent, {low} with a budget below 1000");
}

impl T {
    /// A copy of account `src` at a fresh address with `patch` applied (same owner): a look-alike of another arena's or
    /// an old match's account.
    fn look_alike(&mut self, src: &Pubkey, patch: impl FnOnce(&mut Vec<u8>)) -> Pubkey {
        let mut a = self.svm.get_account(src).unwrap();
        patch(&mut a.data);
        let k = Pubkey::new_unique();
        self.svm.set_account(k, a).unwrap();
        k
    }
}

/// P3 (review M1): the crank checks the EventLog's identity, gated and (Arena build) realtime: another arena's
/// EventLog, or the World again in its place, is a no-op `BAD_ACCOUNTS` (nothing written), so no griefer can make a
/// tick's events land elsewhere or vanish. Realtime (arena build): a read-only Match is refused too (P3, sim.rs).
#[test]
fn v12_crank_needs_the_arenas_own_event_log() {
    let (mut t, _) = T::gated(33, 0xFFF);
    let b = t.beat();
    t.advance(b).unwrap();
    let other = t.look_alike(&t.evlog.clone(), |d| d[8..40].copy_from_slice(Pubkey::new_unique().as_ref()));
    let a = t.auth.insecure_clone();
    for (what, k) in [("another arena's EventLog", other), ("the World as EventLog", t.world)] {
        let before = (t.world_data(), t.svm.get_account(&t.evlog).unwrap().data);
        let mut m = t.tick_metas(true);
        m[2] = w(k);
        t.send(&[t.crank_ix(6000, m)], &[&a]).unwrap();
        let after = t.world_data();
        assert_eq!((after[W_LAST_CODE], &after[W_WORLD..], after[W_PART]), (TC_BAD_ACCOUNTS, &before.0[W_WORLD..], before.0[W_PART]), "gated: {what}");
        assert_eq!(t.svm.get_account(&t.evlog).unwrap().data, before.1, "gated: {what}: the real log untouched");
    }
    t.crank_ladder();
    assert_ne!(t.world_data()[W_LAST_CODE], TC_BAD_ACCOUNTS, "the arena's own EventLog runs");
    // realtime arena (arena build): the same EventLog rule, and the Match must be writable (P3 realtime)
    let mut r = T::new();
    r.new_match([34; 32]);
    r.start_sim().unwrap();
    let other = r.look_alike(&r.evlog.clone(), |d| d[8..40].copy_from_slice(Pubkey::new_unique().as_ref()));
    let ra = r.auth.insecure_clone();
    for (what, idx, k) in [("another arena's EventLog", 2usize, w(other)), ("the World as EventLog", 2, w(r.world)), ("a read-only Match", 3, ro(r.m))] {
        let before = r.world_data();
        let mut m = r.tick_metas(false);
        m[idx] = k;
        r.send(&[r.crank_ix(6000, m)], &[&ra]).unwrap();
        let after = r.world_data();
        assert_eq!((after[W_LAST_CODE], &after[W_WORLD..]), (TC_BAD_ACCOUNTS, &before[W_WORLD..]), "realtime: {what}");
    }
    r.crank(6000, false);
    assert_eq!(r.world_data()[W_LAST_CODE], 0, "realtime: the right accounts run");
}

/// P1 (review L2): at a drop beat's first tick a look-alike DropQueue (another arena's, or this arena's queue of an
/// old match) does not count as the DropQueue: the crank is a no-op `BAD_ACCOUNTS`, the purchase is not skipped.
#[test]
fn v12_crank_refuses_a_wrong_drop_queue() {
    let mut t = T::new();
    t.create_dealt(seed32(8));
    t.open_lobby();
    let buyer = t.econ_setup();
    t.set_gate(1, 0).unwrap();
    for s in 0..12u8 {
        t.join_agent(s, &Keypair::new().pubkey()).unwrap();
    }
    t.start_final([2, 5, 9]).unwrap();
    let dq = t.dq.unwrap();
    loop {
        while !t.reached() {
            t.crank_ladder();
        }
        assert!(t.world_data()[W_PHASE] < DP_DONE, "a drop was bought before DONE");
        let b = t.beat();
        let rush = t.world().round.phase == rush_core::rules::phase::RUSH;
        if rush && t.buy_drop(&buyer, rush_core::drops::kind::LID_FRENZY).is_ok() {
            t.warp_past_deadline();
            t.advance(b).unwrap();
            assert_eq!(t.arena_data()[G_DROP_NEXT], 1, "announced (CP-07)");
            while !t.reached() {
                t.crank_ladder();
            }
            let b2 = t.beat();
            if t.world().round.phase == rush_core::rules::phase::RUSH {
                t.warp_past_deadline();
            }
            t.advance(b2).unwrap();
            assert_eq!(t.arena_data()[G_DROP_CUT], 1);
            let other_arena = t.look_alike(&dq, |d| d[8..40].copy_from_slice(Pubkey::new_unique().as_ref()));
            let old_match = t.look_alike(&dq, |d| d[40..72].copy_from_slice(Pubkey::new_unique().as_ref()));
            for (what, k) in [("another arena's DropQueue", other_arena), ("an old match's DropQueue", old_match)] {
                t.dq = Some(k);
                let before = t.world_data();
                t.crank(6000, true);
                let after = t.world_data();
                assert_eq!((after[W_LAST_CODE], &after[W_WORLD..]), (TC_BAD_ACCOUNTS, &before[W_WORLD..]), "{what}");
            }
            t.dq = Some(dq);
            t.crank_ladder();
            assert_eq!(rush_core::drops::queued(&t.world().drop_queue), 1, "with the real DropQueue the purchase enters");
            return;
        }
        if rush {
            t.warp_past_deadline();
        }
        t.advance(b).unwrap();
    }
}

// ================================================================== W3c: Crown → ArenaVault, claim_crown (vault.rs)

const CORE: Pubkey = Pubkey::from_str_const("CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d");
const ED25519: Pubkey = Pubkey::from_str_const("Ed25519SigVerify111111111111111111111111111");
const IX_SYSVAR: Pubkey = Pubkey::from_str_const("Sysvar1nstructions1111111111111111111111111");
const M_RECEIPT: usize = 295;
const R_FLAGS: usize = M_RECEIPT;
const R_CROWN: usize = M_RECEIPT + 177;
const R_WALLETS: usize = M_RECEIPT + 209;
const R_RESERVED: usize = M_RECEIPT + 801;
const RF_WRITTEN: u8 = 1;
const RF_CROWN: u8 = 4;
const RF_NO_CROWN: u8 = 16;
const CLAIM_DOMAIN: &[u8] = b"fallrush-arena-claim-v1";
const CLUSTER_DEVNET_BUILD: u8 = 1; // the LiteSVM .so is built without `localnet`

impl T {
    fn markets(&self) -> [Pubkey; 5] {
        core::array::from_fn(|k| pda(&[b"market", &[ARENA_ID], &[k as u8]]))
    }
    fn settle_market(&mut self, k: usize, chips: &[Pubkey]) -> Result<(u64, Vec<String>), String> {
        let mut accs = vec![w(self.markets()[k]), ro(self.m)];
        accs.extend(chips.iter().map(|x| w(chips_of(x))));
        let a = self.auth.insecure_clone();
        self.econ(&a, op::SETTLE, 0, 0, accs)
    }
    fn write_receipt(&mut self) -> Result<(u64, Vec<String>), String> {
        let mut accs = vec![w(self.m), ro(self.arena), ro(self.world), ro(self.dq_key())];
        accs.extend(self.markets().iter().map(|k| ro(*k)));
        accs.extend(self.maps.iter().map(|k| ro(*k)));
        let a = self.auth.insecure_clone();
        self.econ(&a, op::WRITE_RECEIPT, 0, 0, accs)
    }
    fn mint_reward(&mut self, what: u64, asset: Pubkey, owner: Pubkey) -> Result<(u64, Vec<String>), String> {
        let accs = vec![w(self.m), w(asset), ro(owner), w(pda(&[b"treasury"])), ro(pda(&[b"assets"])), ro(CORE), ro(SYS)];
        let a = self.auth.insecure_clone();
        self.econ(&a, op::MINT_REWARDS, what, 0, accs)
    }
    /// Plays the open match to DONE with every seat AUTO (deadlines passed).
    fn play_auto_to_done(&mut self) -> u32 {
        let mut beats = 0;
        loop {
            while !self.reached() {
                self.crank_ladder();
            }
            if self.world_data()[W_PHASE] >= DP_DONE {
                return beats;
            }
            let b = self.beat();
            if self.world().round.phase == rush_core::rules::phase::RUSH {
                self.warp_past_deadline();
            }
            self.advance(b).unwrap();
            beats += 1;
        }
    }
}

fn claim_msg(arena: &Pubkey, m: &Pubkey, asset: &Pubkey, claimant: &Pubkey, callsign: &[u8], cluster: u8) -> Vec<u8> {
    let mut v = CLAIM_DOMAIN.to_vec();
    v.extend_from_slice(PID.as_ref());
    v.push(cluster);
    for k in [arena, m, asset, claimant] {
        v.extend_from_slice(k.as_ref());
    }
    v.push(callsign.len() as u8);
    v.extend_from_slice(callsign);
    v
}

/// The Ed25519 precompile instruction (one signature, every offset inside itself unless `point_elsewhere`).
fn ed25519_ix(signer: &Keypair, msg: &[u8], point_elsewhere: bool) -> Instruction {
    let sig = signer.sign_message(msg);
    let (pk_off, sig_off, msg_off) = (16u16, 48u16, 112u16);
    let here = if point_elsewhere { 1u16 } else { u16::MAX };
    let mut d = vec![1u8, 0];
    for x in [sig_off, here, pk_off, u16::MAX, msg_off, msg.len() as u16, u16::MAX] {
        d.extend_from_slice(&x.to_le_bytes());
    }
    d.extend_from_slice(signer.pubkey().as_ref());
    d.extend_from_slice(sig.as_ref());
    d.extend_from_slice(msg);
    Instruction { program_id: ED25519, accounts: vec![], data: d }
}

fn claim_ix(t: &T, claimant: &Pubkey, asset: &Pubkey, callsign: &[u8]) -> Instruction {
    let mut data = d8("global", "claim_crown").to_vec();
    let mut cs = [0u8; 32];
    cs[..callsign.len()].copy_from_slice(callsign);
    data.extend_from_slice(&cs);
    let vault = pda(&[b"vault", t.arena.as_ref()]);
    Instruction { program_id: PID, accounts: vec![AccountMeta::new(*claimant, true), w(t.m), w(*asset), ro(vault), ro(CORE), ro(SYS), ro(IX_SYSVAR)], data }
}

/// W3c (P9): an all-agent gated match settles with its receipt; the agent champion's Crown is minted to the ArenaVault
/// (the receipt records the agent mask, the arena and the champion's claim key + identity hash); the human Crown path
/// refuses (no human champion); claim_crown moves the Crown with a valid signature and rejects a wrong key, a wrong
/// domain (cluster), a wrong callsign, a front-run claimant, an Ed25519 instruction pointing outside itself and a replay.
#[test]
fn w3c_agent_crown_to_the_vault_and_claim() {
    let mut t = T::new();
    t.svm.add_program(CORE, &std::fs::read(root().join("crates/rush-core-sbf-check/tests/fixtures/mpl_core.so")).expect("mpl_core fixture")).unwrap();
    t.create_dealt(seed32(8));
    t.open_lobby();
    let _buyer = t.econ_setup();
    t.set_gate(1, 0).unwrap();
    let claims: Vec<Keypair> = (0..12).map(|_| Keypair::new()).collect();
    for s in 0..12u8 {
        let seat = Keypair::new();
        let cs = format!("agent-{s}");
        t.join_agent_as(s, &seat.pubkey(), &claims[s as usize].pubkey(), cs.as_bytes()).unwrap();
    }
    // a bad callsign is refused at join (charset)
    t.open_lobby_keep_gate_check();
    t.start_final([2, 5, 9]).unwrap();
    let beats = t.play_auto_to_done();
    let md = t.match_data();
    let c = md[M_CHAMP] as usize;
    assert!([2, 5, 9].contains(&c) && md[M_STATUS] == ST_COMPLETED, "agent champion {c}");
    t.arena_auth("end_sim").unwrap();
    for k in 0..5 {
        t.settle_market(k, &[]).unwrap();
    }
    t.write_receipt().unwrap();
    let md = t.match_data();
    assert_eq!(md[R_FLAGS] & (RF_WRITTEN | RF_NO_CROWN), RF_WRITTEN, "receipt written, Crown owed (not NO_CROWN)");
    assert_eq!(md[R_RESERVED + 2] & 1, 1, "xflags VAULT");
    assert_eq!(u16at(&md, R_RESERVED), 0xFFF, "agent mask");
    assert_eq!(&md[R_RESERVED + 4..R_RESERVED + 36], t.arena.as_ref(), "arena");
    assert_eq!(&md[R_WALLETS + 32 * c..R_WALLETS + 32 * c + 32], claims[c].pubkey().as_ref(), "the champion's claim key");
    let id: [u8; 16] = hashv(&[b"fallrush-arena-agent-v1", format!("agent-{c}").as_bytes()]).to_bytes()[..16].try_into().unwrap();
    assert_eq!(&md[R_RESERVED + 36 + 16 * c..R_RESERVED + 52 + 16 * c], &id, "identity hash");
    // mint: the human Crown path refuses an agent champion; the vault item only to the vault
    let crown = pda(&[b"crown", t.m.as_ref()]);
    let vault = pda(&[b"vault", t.arena.as_ref()]);
    t.svm.airdrop(&pda(&[b"treasury"]), 1_000_000_000).unwrap();
    assert!(t.mint_reward(0, crown, claims[c].pubkey()).is_err(), "human Crown path: no human champion");
    assert!(custom(&t.mint_reward(13, crown, claims[c].pubkey()).unwrap_err(), 6000), "vault Crown to a wallet: Unauthorized");
    let (mint_cu, _) = t.mint_reward(13, crown, vault).unwrap();
    let ca = t.svm.get_account(&crown).unwrap();
    assert_eq!((ca.owner, &ca.data[1..33]), (CORE, vault.as_ref()), "Core asset owned by the ArenaVault");
    assert!(t.mint_reward(13, crown, vault).is_err(), "no second mint");
    let md = t.match_data();
    assert_eq!((md[R_FLAGS] & RF_CROWN, &md[R_CROWN..R_CROWN + 32]), (RF_CROWN, crown.as_ref()), "receipt: CROWN + asset");
    // claim_crown
    let (alice, bob) = (Keypair::new(), Keypair::new());
    t.svm.airdrop(&alice.pubkey(), 1_000_000_000).unwrap();
    t.svm.airdrop(&bob.pubkey(), 1_000_000_000).unwrap();
    let cs = format!("agent-{c}");
    let good = claim_msg(&t.arena, &t.m, &crown, &alice.pubkey(), cs.as_bytes(), CLUSTER_DEVNET_BUILD);
    let try_claim = |t: &mut T, signer: &Keypair, msg: &[u8], sender: &Keypair, callsign: &str, elsewhere: bool| {
        let ixs = [ed25519_ix(signer, msg, elsewhere), claim_ix(t, &sender.pubkey(), &crown, callsign.as_bytes())];
        let k = sender.insecure_clone();
        t.send(&ixs, &[&k])
    };
    let other = &claims[(c + 1) % 12];
    let wrong_cluster = claim_msg(&t.arena, &t.m, &crown, &alice.pubkey(), cs.as_bytes(), 0);
    let wrong_callsign = claim_msg(&t.arena, &t.m, &crown, &alice.pubkey(), b"agent-x", CLUSTER_DEVNET_BUILD);
    let e = try_claim(&mut t, other, &good, &alice, &cs, false).unwrap_err();
    assert!(custom(&e, 6115), "wrong key: {e}");
    assert!(custom(&try_claim(&mut t, &claims[c], &wrong_cluster, &alice, &cs, false).unwrap_err(), 6115), "wrong domain (cluster)");
    let mut bad_domain = good.clone();
    bad_domain[0] ^= 1;
    assert!(custom(&try_claim(&mut t, &claims[c], &bad_domain, &alice, &cs, false).unwrap_err(), 6115), "wrong domain tag");
    assert!(custom(&try_claim(&mut t, &claims[c], &wrong_callsign, &alice, "agent-x", false).unwrap_err(), 6115), "wrong callsign");
    assert!(custom(&try_claim(&mut t, &claims[c], &good, &bob, &cs, false).unwrap_err(), 6115), "front-run: Alice's signed claim sent by Bob");
    let e = try_claim(&mut t, &claims[c], &good, &alice, &cs, true).unwrap_err();
    assert!(e.contains("InstructionError(0,"), "Ed25519 offsets pointing at the claim: the precompile itself refuses: {e}");
    let (claim_cu, _) = try_claim(&mut t, &claims[c], &good, &alice, &cs, false).unwrap();
    let ca = t.svm.get_account(&crown).unwrap();
    assert_eq!(&ca.data[1..33], alice.pubkey().as_ref(), "the claimant owns the Crown");
    assert_eq!(t.match_data()[R_RESERVED + 2] & 2, 2, "xflags CLAIMED");
    assert!(custom(&try_claim(&mut t, &claims[c], &good, &alice, &cs, false).unwrap_err(), 6116), "replay: AlreadyClaimed");
    println!("W3c: final_only {beats} beats, agent champion slot {c}; vault Crown mint {mint_cu} CU; claim_crown (ed25519 + Core transfer) {claim_cu} CU");
}

impl T {
    /// join_agent refuses a callsign outside [A-Za-z0-9_-] (on a spare slot of a fresh lobby check, without changing
    /// this lobby: the match must be Dealt and the slot free, so this uses a throwaway arena).
    fn open_lobby_keep_gate_check(&mut self) {
        let mut t2 = T::new();
        t2.new_match([29; 32]);
        t2.set_gate(1, 0).unwrap();
        assert!(custom(&t2.join_agent_as(0, &Keypair::new().pubkey(), &Keypair::new().pubkey(), b"bad name!").unwrap_err(), 6113), "callsign charset");
        t2.join_agent_as(0, &Keypair::new().pubkey(), &Keypair::new().pubkey(), b"ok_name-1").unwrap();
    }
}

/// W3c: an aborted gated match refunds its bets (the existing ABORTED rule: every stake back, no fee) and owes no
/// Crown; the receipt of an Aborted match can still be written (no VAULT flag).
#[test]
fn w3c_aborted_gated_match_refunds() {
    let mut t = T::new();
    t.create_dealt(seed32(30));
    t.open_lobby();
    let buyer = t.econ_setup();
    t.set_gate(1, 0).unwrap();
    for s in 0..12u8 {
        t.join_agent_as(s, &Keypair::new().pubkey(), &Keypair::new().pubkey(), b"a").unwrap();
    }
    t.start_sim().unwrap();
    let bal = |t: &T| u64::from_le_bytes(t.svm.get_account(&chips_of(&buyer.pubkey())).unwrap().data[40..48].try_into().unwrap());
    let before = bal(&t);
    let accs = vec![w(chips_of(&buyer.pubkey())), w(t.markets()[0]), ro(t.m), ro(t.arena), ro(t.world)];
    let bk = buyer.insecure_clone();
    t.econ(&bk, op::PLACE_BET, 3, 10_000_000, accs).unwrap();
    assert_eq!(bal(&t), before - 10_000_000, "stake taken");
    to_first_rush_gate(&mut t);
    t.abort_match().unwrap();
    t.crank(6000, true);
    t.arena_auth("abort_arena").unwrap();
    t.settle_market(0, &[buyer.pubkey()]).unwrap();
    for k in 1..5 {
        t.settle_market(k, &[]).unwrap();
    }
    assert_eq!(bal(&t), before, "aborted: the stake is refunded in full");
    t.write_receipt().unwrap();
    let md = t.match_data();
    assert_eq!((md[M_STATUS], md[R_RESERVED + 2] & 1, md[R_FLAGS] & RF_CROWN), (ST_ABORTED, 0, 0), "Aborted: no vault Crown");
    println!("W3c abort: bet {} → refunded {}", 10_000_000, bal(&t) - (before - 10_000_000));
}

// ------------------------------------------------------------------ W3c, CP-02 mandatory fixes

const MAGIC_PROGRAM: Pubkey = Pubkey::from_str_const("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Pubkey = Pubkey::from_str_const("MagicContext1111111111111111111111111111111");

impl T {
    /// `finalize_match` / `finalize_match_action` (the Magic program is a stand-in: only the program's checks before
    /// the CPI are meaningful in LiteSVM).
    fn finalize_ix(&mut self, action: bool) -> Result<(u64, Vec<String>), String> {
        if self.svm.get_account(&MAGIC_PROGRAM).map_or(true, |a| !a.executable) {
            self.svm.add_program(MAGIC_PROGRAM, &std::fs::read(root().join("crates/target/deploy/rush_core_sbf_check.so")).expect("cargo build-sbf of rush-core-sbf-check")).unwrap();
        }
        let (a, c, m) = (self.auth.pubkey(), self.config, self.m);
        let mut metas = vec![AccountMeta::new(a, true), ro(c), w(m)];
        if action {
            metas.push(ro(pda(&[b"escrow_auth"])));
        }
        metas.extend([ro(MAGIC_PROGRAM), w(MAGIC_CONTEXT)]);
        let name = if action { "finalize_match_action" } else { "finalize_match" };
        let k = self.auth.insecure_clone();
        self.send(&[Instruction { program_id: PID, accounts: metas, data: d8("global", name).to_vec() }], &[&k])
    }
}

/// CP-02 (1): no stranded Crown. `join_agent` refuses a claim key without a callsign (6113); and when a claim key has
/// no identity (id16 = 0, patched in: no instruction can produce it now) the receipt owes no vault Crown (NO_CROWN,
/// no VAULT), so nothing sits in the vault that `claim_crown` (which checks id16) could never release.
#[test]
fn w3c_no_stranded_crown() {
    let mut t2 = T::new();
    t2.new_match([32; 32]);
    t2.set_gate(1, 0).unwrap();
    assert!(custom(&t2.join_agent_as(0, &Keypair::new().pubkey(), &Keypair::new().pubkey(), b"").unwrap_err(), 6113), "claim key without a callsign");
    t2.join_agent_as(0, &Keypair::new().pubkey(), &Pubkey::default(), b"").unwrap(); // no key, no callsign: fine (no Crown claim)

    let mut t = T::new();
    t.create_dealt(seed32(8));
    t.open_lobby();
    let _buyer = t.econ_setup();
    t.set_gate(1, 0).unwrap();
    for s in 0..12u8 {
        t.join_agent_as(s, &Keypair::new().pubkey(), &Keypair::new().pubkey(), format!("agent-{s}").as_bytes()).unwrap();
    }
    // every id16 zeroed (state no instruction can reach now: the receipt rule must still hold)
    let mut acc = t.svm.get_account(&t.m).unwrap();
    acc.data[R_RESERVED + 36..R_RESERVED + 36 + 16 * 12].fill(0);
    t.svm.set_account(t.m, acc).unwrap();
    t.start_final([2, 5, 9]).unwrap();
    t.play_auto_to_done();
    assert_eq!(t.match_data()[M_STATUS], ST_COMPLETED);
    t.arena_auth("end_sim").unwrap();
    for k in 0..5 {
        t.settle_market(k, &[]).unwrap();
    }
    t.write_receipt().unwrap();
    let md = t.match_data();
    assert_eq!((md[R_FLAGS] & RF_NO_CROWN, md[R_RESERVED + 2] & 1), (RF_NO_CROWN, 0), "no identity: NO_CROWN, no VAULT");
    let crown = pda(&[b"crown", t.m.as_ref()]);
    let vault = pda(&[b"vault", t.arena.as_ref()]);
    t.svm.airdrop(&pda(&[b"treasury"]), 1_000_000_000).unwrap();
    t.svm.add_program(CORE, &std::fs::read(root().join("crates/rush-core-sbf-check/tests/fixtures/mpl_core.so")).expect("mpl_core fixture")).unwrap();
    assert!(t.mint_reward(13, crown, vault).is_err(), "nothing to mint to the vault");
}

/// CP-02 (2): a Completed gated match whose markets were never opened cannot finalize without its receipt, on either
/// finalize path (ReceiptNotReady, before any Magic CPI); an Aborted gated match finalizes without one.
#[test]
fn w3c_gated_finalize_needs_the_receipt() {
    let mut t = T::new();
    t.new_match(seed32(8));
    t.set_gate(1, 0).unwrap();
    for s in 0..12u8 {
        t.join_agent(s, &Keypair::new().pubkey()).unwrap();
    }
    t.start_final([2, 5, 9]).unwrap();
    assert_eq!(t.match_data()[R_RESERVED + 2] & 8, 8, "xflags GATED set at the gated start");
    t.play_auto_to_done();
    assert_eq!(t.match_data()[M_STATUS], ST_COMPLETED);
    t.arena_auth("end_sim").unwrap();
    for action in [false, true] {
        let e = t.finalize_ix(action).unwrap_err();
        assert!(e.contains("ReceiptNotReady"), "finalize (action {action}) without the receipt: {e}");
    }
    // an aborted gated match needs no receipt (it gets past the program's checks, into the Magic stand-in)
    let mut a = T::new();
    a.new_match(seed32(9));
    a.set_gate(1, 0).unwrap();
    a.join_agent(0, &Keypair::new().pubkey()).unwrap();
    a.start_sim().unwrap();
    a.abort_match().unwrap();
    let e = a.finalize_ix(false).err().unwrap_or_default();
    assert!(!e.contains("ReceiptNotReady"), "Aborted: no receipt needed: {e}");
}

// ------------------------------------------------------------------ W3c review fixes (M2, M4, L3, L4)

const COMPUTE_BUDGET: Pubkey = Pubkey::from_str_const("ComputeBudget111111111111111111111111111111");

/// An all-agent `final_only` match played to DONE and settled, receipt written (VAULT): (t, claim keys, champion).
fn settled_vault_match(seed: u64) -> (T, Vec<Keypair>, usize) {
    let mut t = T::new();
    t.svm.add_program(CORE, &std::fs::read(root().join("crates/rush-core-sbf-check/tests/fixtures/mpl_core.so")).expect("mpl_core fixture")).unwrap();
    t.create_dealt(seed32(seed));
    t.open_lobby();
    let _ = t.econ_setup();
    t.set_gate(1, 0).unwrap();
    let claims: Vec<Keypair> = (0..12).map(|_| Keypair::new()).collect();
    for s in 0..12u8 {
        t.join_agent_as(s, &Keypair::new().pubkey(), &claims[s as usize].pubkey(), format!("agent-{s}").as_bytes()).unwrap();
    }
    t.start_final([2, 5, 9]).unwrap();
    t.play_auto_to_done();
    let c = t.match_data()[M_CHAMP] as usize;
    t.arena_auth("end_sim").unwrap();
    for k in 0..5 {
        t.settle_market(k, &[]).unwrap();
    }
    t.write_receipt().unwrap();
    assert_eq!(t.match_data()[R_RESERVED + 2] & 1, 1, "VAULT");
    t.svm.airdrop(&pda(&[b"treasury"]), 1_000_000_000).unwrap();
    (t, claims, c)
}

/// Review M2: the gated start needs the arena's econ accounts (drop_queue, market_0 … market_4 as remaining accounts,
/// each this arena's, program-owned): left out, or a wrong / missing Market → `BadDropQueue` (6114).
#[test]
fn w3c_gated_start_needs_the_econ_accounts() {
    let mut t = T::new();
    t.new_match(seed32(8));
    t.set_gate(1, 0).unwrap();
    t.join_agent(0, &Keypair::new().pubkey()).unwrap();
    let auth = t.auth.pubkey();
    let base = vec![ro(auth), w(t.arena), w(t.world), w(t.m), ro(t.maps[4])];
    let mut swapped = t.econ_metas();
    swapped.swap(1, 2);
    let mut missing = t.econ_metas();
    missing.pop();
    let mut fake = t.econ_metas();
    fake[3] = ro(t.look_alike(&pda(&[b"market", &[ARENA_ID], &[2]]), |_| {}));
    for (what, extra) in [("none", vec![]), ("markets swapped", swapped), ("a market missing", missing), ("a look-alike market", fake)] {
        let mut m = base.clone();
        m.extend(extra);
        let e = t.auth_ix(d8("global", "start_sim").to_vec(), m).unwrap_err();
        assert!(custom(&e, 6114), "gated start, {what}: {e}");
    }
    t.start_sim().unwrap();
}

impl T {
    /// `mint_rewards_action(whats)` as the Magic program's post-undelegate action sends it: the item metas, then the
    /// program id, the escrow authority PDA and the escrow PDA as a signer (the validator signs for it; LiteSVM runs
    /// this transaction with sigverify off, the only way to present that signer here).
    fn magic_action(&mut self, items: &[(u8, Pubkey, Pubkey)]) -> Result<(u64, Vec<String>), String> {
        let mut data = d8("global", "mint_rewards_action").to_vec();
        data.extend_from_slice(&(items.len() as u32).to_le_bytes());
        data.extend(items.iter().map(|i| i.0));
        let mut metas = Vec::new();
        for (_, asset, owner) in items {
            metas.extend([w(self.m), w(*asset), ro(*owner), w(pda(&[b"treasury"])), ro(pda(&[b"assets"])), ro(CORE), ro(SYS)]);
        }
        let auth = pda(&[b"escrow_auth"]);
        let delegation = Pubkey::from_str_const("DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh");
        let escrow = Pubkey::find_program_address(&[b"balance", auth.as_ref(), &[255]], &delegation).0; // econ::ESCROW_INDEX = 255
        metas.extend([ro(PID), ro(auth), AccountMeta::new_readonly(escrow, true)]);
        let ix = Instruction { program_id: PID, accounts: metas, data };
        let payer = self.auth.insecure_clone();
        let mut tx = Transaction::new_unsigned(Message::new(&[ix], Some(&payer.pubkey())));
        tx.partial_sign(&[&payer], self.svm.latest_blockhash());
        self.svm = std::mem::take(&mut self.svm).with_sigverify(false);
        let r = self.svm.send_transaction(tx).map(|m| (m.compute_units_consumed, m.logs)).map_err(|e| format!("{:?} {}", e.err, e.meta.logs.join(" | ")));
        self.svm = std::mem::take(&mut self.svm).with_sigverify(true);
        self.svm.expire_blockhash();
        r
    }
}

/// Review M4 + L4: the Magic Action's item 13 (`mint_rewards_action([13])`, the handler the post-undelegate action
/// runs) mints the vault Crown, with the Crown PDA pre-funded by a griefer (L4: drained to the treasury, not a
/// blocker); run again it is a no-op (already minted: `still_owed` false, the action never fails). CU measured.
/// A gated match has no human seat (P8), so "humans + 13" (capsules beside item 13) cannot occur.
#[test]
fn w3c_magic_action_item_13() {
    let (mut t, _claims, _c) = settled_vault_match(8);
    let crown = pda(&[b"crown", t.m.as_ref()]);
    let vault = pda(&[b"vault", t.arena.as_ref()]);
    t.svm.airdrop(&crown, 5_000_000).unwrap(); // L4: the griefer's pre-fund
    let tre0 = t.svm.get_account(&pda(&[b"treasury"])).unwrap().lamports;
    let (cu, logs) = t.magic_action(&[(13, crown, vault)]).unwrap_or_else(|e| panic!("action [13]: {e}"));
    let ca = t.svm.get_account(&crown).unwrap();
    assert_eq!((ca.owner, &ca.data[1..33]), (CORE, vault.as_ref()), "the action minted the vault Crown");
    assert_eq!(t.match_data()[R_FLAGS] & RF_CROWN, RF_CROWN);
    // L4 / review L-6: the griefer's 5,000,000 lamports went to the treasury (which then paid the asset's rent)
    let tre1 = t.svm.get_account(&pda(&[b"treasury"])).unwrap().lamports;
    assert_eq!(tre1, tre0 + 5_000_000 - ca.lamports, "treasury = before + the drained pre-fund - the Crown's rent");
    let (cu2, _) = t.magic_action(&[(13, crown, vault)]).unwrap();
    println!("W3c Magic Action [13]: {cu} CU (pre-funded Crown PDA drained; treasury before {tre0}); again (already minted, no-op): {cu2} CU; budget 40,000 + 110,000 + 30,000");
    let _ = logs;
}

/// Review L4 (retry path): `mint_rewards(13)` with the Crown PDA pre-funded still mints (the PDA is drained first).
#[test]
fn w3c_prefunded_crown_pda_does_not_block() {
    let (mut t, _claims, _c) = settled_vault_match(8);
    let crown = pda(&[b"crown", t.m.as_ref()]);
    let vault = pda(&[b"vault", t.arena.as_ref()]);
    t.svm.airdrop(&crown, 5_000_000).unwrap();
    t.mint_reward(13, crown, vault).unwrap_or_else(|e| panic!("mint_rewards(13) with a pre-funded PDA: {e}"));
    assert_eq!(t.svm.get_account(&crown).unwrap().owner, CORE);
}

/// Review L3: claim_crown's Ed25519 introspection, each rule with its error code: two signatures in the precompile
/// instruction, the precompile not immediately before the claim, a claim at instruction index 0, offsets pointing
/// into another instruction (the precompile verified, the program refuses: `0xFFFF` rule) → `BadClaim` 6115; then a
/// valid claim, and a replay → `AlreadyClaimed` 6116.
#[test]
fn w3c_claim_introspection_rules() {
    let (mut t, claims, c) = settled_vault_match(8);
    let crown = pda(&[b"crown", t.m.as_ref()]);
    let vault = pda(&[b"vault", t.arena.as_ref()]);
    t.mint_reward(13, crown, vault).unwrap();
    let alice = Keypair::new();
    t.svm.airdrop(&alice.pubkey(), 1_000_000_000).unwrap();
    let cs = format!("agent-{c}");
    let msg = claim_msg(&t.arena, &t.m, &crown, &alice.pubkey(), cs.as_bytes(), CLUSTER_DEVNET_BUILD);
    let key = &claims[c];
    let claim = claim_ix(&t, &alice.pubkey(), &crown, cs.as_bytes());
    let send = |t: &mut T, ixs: &[Instruction]| {
        let k = alice.insecure_clone();
        t.send(ixs, &[&k])
    };
    // two signatures (both valid: the claim key and another key over the same message)
    let other = Keypair::new();
    let (s1, s2) = (key.sign_message(&msg), other.sign_message(&msg));
    let hdr = 2 + 2 * 14;
    let (pk1, sg1, pk2, sg2, mo) = (hdr, hdr + 32, hdr + 96, hdr + 128, hdr + 192);
    let mut d = vec![2u8, 0];
    for (so, po) in [(sg1, pk1), (sg2, pk2)] {
        for x in [so as u16, u16::MAX, po as u16, u16::MAX, mo as u16, msg.len() as u16, u16::MAX] {
            d.extend_from_slice(&x.to_le_bytes());
        }
    }
    d.extend_from_slice(key.pubkey().as_ref());
    d.extend_from_slice(s1.as_ref());
    d.extend_from_slice(other.pubkey().as_ref());
    d.extend_from_slice(s2.as_ref());
    d.extend_from_slice(&msg);
    let two = Instruction { program_id: ED25519, accounts: vec![], data: d };
    let e = send(&mut t, &[two, claim.clone()]).unwrap_err();
    assert!(custom(&e, 6115), "two signatures: {e}");
    // the precompile not immediately before the claim
    let cb = Instruction { program_id: COMPUTE_BUDGET, accounts: vec![], data: [vec![2u8], 400_000u32.to_le_bytes().to_vec()].concat() };
    let e = send(&mut t, &[ed25519_ix(key, &msg, false), cb, claim.clone()]).unwrap_err();
    assert!(custom(&e, 6115), "precompile not right before: {e}");
    // the claim at index 0 (no instruction before it)
    let e = send(&mut t, &[claim.clone()]).unwrap_err();
    assert!(custom(&e, 6115), "claim at index 0: {e}");
    // offsets into another instruction: the signature, key and message ride as trailing bytes of the claim's data
    // (instruction 1), which the precompile verifies; the same bytes also sit at the same offsets inside the
    // precompile's own data, so only the program's "indexes must be u16::MAX" rule can refuse this
    let mut carrier = claim.clone();
    let base = carrier.data.len().max(16);
    carrier.data.resize(base, 0);
    let blob = [key.pubkey().as_ref(), key.sign_message(&msg).as_ref(), &msg[..]].concat();
    carrier.data.extend_from_slice(&blob);
    let mut d = vec![1u8, 0];
    for x in [(base + 32) as u16, 1, base as u16, 1, (base + 96) as u16, msg.len() as u16, 1] {
        d.extend_from_slice(&x.to_le_bytes());
    }
    d.resize(base, 0);
    d.extend_from_slice(&blob);
    let elsewhere = Instruction { program_id: ED25519, accounts: vec![], data: d };
    let e = send(&mut t, &[elsewhere, carrier]).unwrap_err();
    assert!(custom(&e, 6115), "offsets into the claim instruction: only the u16::MAX rule refuses it: {e}");
    // valid, then a replay
    send(&mut t, &[ed25519_ix(key, &msg, false), claim.clone()]).unwrap();
    let e = send(&mut t, &[ed25519_ix(key, &msg, false), claim]).unwrap_err();
    assert!(custom(&e, 6116), "replay: {e}");
}

// ------------------------------------------------------------------ CP-07 (markets.md §10.1 / §10.2, lead corrections)

impl T {
    fn bet_champion(&mut self, who: &Keypair, slot: u8) -> Result<(u64, Vec<String>), String> {
        let accs = vec![w(chips_of(&who.pubkey())), w(pda(&[b"market", &[ARENA_ID], &[0]])), ro(self.m), ro(self.arena), ro(self.world)];
        let k = who.insecure_clone();
        self.econ(&k, op::PLACE_BET, slot as u64, 1_000_000, accs)
    }
}

/// CP-07 §10.1 (with the lead's correction b): on a GATED arena the Champion market is closed while the World is in
/// RUSH **or the open beat has any reveal** (reveals are public; in COUNTDOWN they can open before the first RUSH beat).
/// Before the first reveal of the lobby / intro beats a bet lands; a reveal in a non-RUSH beat closes it; at a RUSH gate
/// it is closed; at a later non-RUSH gate with no reveal it is open again. (A realtime arena's Champion window is
/// unchanged: the econ suite runs on the arena build too.)
#[test]
fn cp07_champion_locked_while_reveals_or_rush() {
    let mut t = T::new();
    t.create_dealt(seed32(12));
    t.open_lobby();
    let buyer = t.econ_setup();
    t.set_gate(1, 0).unwrap();
    let seats: Vec<Keypair> = (0..12).map(|_| Keypair::new()).collect();
    for s in 0..12u8 {
        t.svm.airdrop(&seats[s as usize].pubkey(), 1_000_000_000).unwrap();
        t.join_agent(s, &seats[s as usize].pubkey()).unwrap();
    }
    t.start_sim().unwrap();
    t.bet_champion(&buyer, 3).unwrap_or_else(|e| panic!("beat 0, no reveal: open: {e}"));
    // a reveal in a non-RUSH beat (every eligible seat commits, then one reveals): closed
    let b = t.beat();
    assert_ne!(t.world().round.phase, rush_core::rules::phase::RUSH);
    let elig = u16at(&t.arena_data(), G_ELIG);
    let mut salts = Vec::new();
    for s in 0..12u8 {
        if elig >> s & 1 == 1 {
            salts.push((s, t.commit_for(&seats[s as usize], s, b, 0, -1)));
        }
    }
    let (s0, salt0) = salts[0];
    t.reveal(s0, b, 0, -1, salt0).unwrap();
    let e = t.bet_champion(&buyer, 3).unwrap_err();
    assert!(e.contains("MarketClosed"), "a reveal of the open beat is public: closed: {e}");
    // to the first RUSH gate: closed
    t.advance(b).unwrap();
    let (mut cu, mut f) = ([0u64; 4], 0);
    t.run_to_gate(&mut cu, &mut f);
    to_first_rush_gate(&mut t);
    let e = t.bet_champion(&buyer, 3).unwrap_err();
    assert!(e.contains("MarketClosed"), "RUSH gate: closed: {e}");
    // on to a later non-RUSH gate with no reveal yet: open again (round 1 result / intermission)
    let mut reopened = false;
    for _ in 0..400 {
        let b = t.beat();
        if t.world().round.phase == rush_core::rules::phase::RUSH {
            t.warp_past_deadline();
        } else if t.world().dir.round >= 1 && u16at(&t.arena_data(), G_REVEAL) == 0 {
            if t.bet_champion(&buyer, 3).is_ok() {
                reopened = true;
                break;
            }
        }
        t.advance(b).unwrap();
        t.run_to_gate(&mut cu, &mut f);
        if t.world_data()[W_PHASE] >= DP_DONE {
            break;
        }
    }
    assert!(reopened, "a non-RUSH gate after RUSH, no reveal: open again");
}

/// CP-07 (c): on a GATED arena a Chaos Drop that can no longer land is refused (`DropClosed`) instead of taking chips:
/// after the Match was aborted (a crank set `over = 2`) the World can still be in the Final's RUSH, but no advance can
/// follow. (Purchases made in the Final's last two beats can still be lost: the end of the Final is not known at
/// purchase time; interface §13.)
#[test]
fn cp07_drop_refused_when_it_cannot_land() {
    let mut t = T::new();
    t.create_dealt(seed32(8));
    t.open_lobby();
    let buyer = t.econ_setup();
    t.set_gate(1, 0).unwrap();
    for s in 0..12u8 {
        t.join_agent(s, &Keypair::new().pubkey()).unwrap();
    }
    t.start_final([2, 5, 9]).unwrap();
    // to a Final RUSH gate where a purchase is accepted; the purchase is then rolled back (DropQueue + chips restored,
    // nothing announced yet), so the same purchase is known to be valid apart from the new rule
    let (dq, chips) = (t.dq.unwrap(), chips_of(&buyer.pubkey()));
    let mut on_sale_at = None;
    for _ in 0..200 {
        while !t.reached() {
            t.crank_ladder();
        }
        if t.world_data()[W_PHASE] >= DP_DONE {
            break;
        }
        let b = t.beat();
        if t.world().round.phase == rush_core::rules::phase::RUSH {
            let saved = (t.svm.get_account(&dq).unwrap(), t.svm.get_account(&chips).unwrap());
            if let Some(k) = (1..=rush_core::drops::kind::COUNT).find(|&k| t.buy_drop(&buyer, k).is_ok()) {
                t.svm.set_account(dq, saved.0).unwrap();
                t.svm.set_account(chips, saved.1).unwrap();
                on_sale_at = Some(k);
                break;
            }
            t.warp_past_deadline();
        }
        t.advance(b).unwrap();
    }
    assert!(on_sale_at.is_some(), "reached a Final RUSH gate");
    t.abort_match().unwrap();
    t.crank(6000, true);
    assert_eq!(t.arena_data()[G_OVER], 2);
    assert_eq!(t.world().round.phase, rush_core::rules::phase::RUSH, "the World is still in RUSH");
    let e = t.buy_drop(&buyer, on_sale_at.unwrap()).unwrap_err();
    assert!(e.contains("DropClosed"), "no advance can follow: refused: {e}");
}

/// CP-07 (c), diagnostic for the docs: the round phase at each of the last gates of a `final_only` match (does an
/// advance follow the last RUSH beat?). Printed, and the last gate is DONE.
#[test]
fn cp07_gates_after_the_last_rush_beat() {
    let mut t = T::new();
    t.new_match(seed32(8));
    t.set_gate(1, 0).unwrap();
    for s in 0..12u8 {
        t.join_agent(s, &Keypair::new().pubkey()).unwrap();
    }
    t.start_final([2, 5, 9]).unwrap();
    let mut gates: Vec<(u8, u8)> = Vec::new();
    loop {
        while !t.reached() {
            t.crank_ladder();
        }
        gates.push((t.world().round.phase, t.world_data()[W_PHASE]));
        if t.world_data()[W_PHASE] >= DP_DONE {
            break;
        }
        let b = t.beat();
        if t.world().round.phase == rush_core::rules::phase::RUSH {
            t.warp_past_deadline();
        }
        t.advance(b).unwrap();
    }
    let last_rush = gates.iter().rposition(|g| g.0 == rush_core::rules::phase::RUSH).unwrap();
    println!("CP-07: {} gates; after the last RUSH gate (#{last_rush}) come {} more gates (round phase, director phase): {:?}", gates.len(), gates.len() - 1 - last_rush, &gates[last_rush..]);
    assert_eq!(gates.last().unwrap().1, DP_DONE);
}

/// Review M-A: the CP-07 Champion lock applies to bets only. The permissionless close of an open SealedEscrow keys
/// on the Champion market's own window: during a round-1 RUSH beat of a gated full match (Champion still open by the
/// market rule) the close is refused `SealedState`.
#[test]
fn cp07_lock_does_not_close_the_sealed_escrow() {
    let mut t = T::new();
    t.create_dealt(seed32(12));
    t.open_lobby();
    let _ = t.econ_setup();
    let (cfg, arena) = (t.config, t.arena);
    let escrow = pda(&[b"sealed", arena.as_ref()]);
    let market0 = pda(&[b"market", &[ARENA_ID], &[0]]);
    let p6 = |t: &mut T, o: u8, a: u64, b: u64, accs: Vec<AccountMeta>| {
        let mut data = d8("global", "p6").to_vec();
        data.push(o);
        data.extend_from_slice(&a.to_le_bytes());
        data.extend_from_slice(&b.to_le_bytes());
        data.extend_from_slice(&[0u8; 32]);
        let k = t.auth.insecure_clone();
        let mut metas = vec![AccountMeta::new(k.pubkey(), true)];
        metas.extend(accs);
        t.send(&[Instruction { program_id: PID, accounts: metas, data }], &[&k])
    };
    p6(&mut t, 1, ARENA_ID as u64, 0, vec![ro(cfg), ro(arena), w(escrow), ro(SYS)]).unwrap();
    let m = t.m;
    p6(&mut t, 2, 0, 0, vec![ro(arena), w(escrow), ro(market0), ro(m)]).unwrap();
    t.set_gate(1, 0).unwrap();
    for s in 0..12u8 {
        t.join_agent(s, &Keypair::new().pubkey()).unwrap();
    }
    t.start_sim().unwrap();
    to_first_rush_gate(&mut t);
    assert_eq!(t.world().dir.round, 1, "a round-1 RUSH gate");
    let world = t.world;
    let e = p6(&mut t, 7, 0, 0, vec![w(escrow), ro(market0), ro(m), ro(arena), ro(world)]).unwrap_err();
    assert!(e.contains("SealedState"), "the escrow stays open while the Champion market is: {e}");
}

// ================================================================== A12: an arena back to realtime after a gated match

const A_MATCH: usize = 40;
const A_STATUS: usize = 1409;
const A_SLOT_MS: usize = 1426;
const AS_LOBBY: u8 = 1;
const AS_DONE: u8 = 3;

/// The plan of `tools/arena-bridge/r5/arena-realtime.ts` for an arena left by a gated match (agents still seated):
/// `[open_lobby(the arena's own match_account), set_gate(REALTIME, the same window), end_sim]`, one transaction.
fn realtime_ixs(t: &T) -> Vec<Instruction> {
    let a = t.arena_data();
    let m = pk(&a, A_MATCH);
    let window_ms = u32at(&a, G_WINDOW) * a[A_SLOT_MS].max(1) as u32;
    let auth = AccountMeta::new_readonly(t.auth.pubkey(), true);
    let mut open = d8("global", "open_lobby").to_vec();
    open.extend_from_slice(m.as_ref());
    let mut lobby = vec![auth.clone(), w(t.arena), ro(t.world)];
    lobby.extend(t.inputs.iter().map(|k| w(*k)));
    let mut gate = d8("global", "set_gate").to_vec();
    gate.push(0);
    gate.extend_from_slice(&window_ms.to_le_bytes());
    vec![
        Instruction { program_id: PID, accounts: lobby, data: open },
        Instruction { program_id: PID, accounts: vec![auth.clone(), w(t.arena)], data: gate },
        Instruction { program_id: PID, accounts: vec![auth, w(t.arena), ro(t.world)], data: d8("global", "end_sim").to_vec() },
    ]
}

fn b64enc(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

/// A12 (devnet arena 1 after the A6/A12 agent matches): a full 12-agent gated match leaves the arena DONE with
/// gate_mode 1 and agent_mask 0xFFF, so a phone's join_lobby is refused (GateBadArg 6113, the relay's "AI-agent match"
/// text) and `set_gate(REALTIME)` alone is refused (P7). The script's one transaction brings it back: realtime, no
/// agents, DONE (not joinable until a host opens the next lobby), the same match pointer and window; after the next
/// `open_lobby` a phone joins.
#[test]
fn a12_arena_back_to_realtime_after_a_gated_match() {
    let (mut t, _) = play(&Play { name: "a12-realtime", seed: seed32(2), mask: 0xFFF, final_slots: None, sched: Sched::W2(2), drop_kind: 0 });
    let a = t.arena_data();
    assert_eq!((a[A_STATUS], a[G_MODE], u16at(&a, G_AGENTS), a[G_OVER]), (AS_DONE, 1, 0xFFF, 1), "the state devnet arena 1 is in");
    let (old_m, win) = (t.m, u32at(&a, G_WINDOW));
    assert_eq!(pk(&a, A_MATCH), old_m);
    // A12_DUMP=<dir>: this state as `solana-test-validator --account` files + the (test-only) authority key, for the
    // script's own run on a local validator (docs/proof/A12-hosting.md)
    if let Ok(dir) = std::env::var("A12_DUMP") {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir).unwrap();
        let mut keys = vec![t.arena, t.world, t.m];
        keys.extend(t.inputs);
        for k in keys {
            let acc = t.svm.get_account(&k).unwrap();
            assert_eq!(b64(&b64enc(&acc.data)), acc.data, "base64 round trip");
            let j = format!(
                "{{\"pubkey\":\"{k}\",\"account\":{{\"lamports\":{},\"data\":[\"{}\",\"base64\"],\"owner\":\"{}\",\"executable\":false,\"rentEpoch\":0,\"space\":{}}}}}",
                acc.lamports,
                b64enc(&acc.data),
                acc.owner,
                acc.data.len()
            );
            std::fs::write(dir.join(format!("{k}.json")), j).unwrap();
        }
        std::fs::write(dir.join("authority.json"), format!("{:?}", t.auth.to_bytes().to_vec())).unwrap();
    }
    // before: the phone is refused, and set_gate(REALTIME) alone is refused while agents hold seats
    assert!(custom(&t.human_join(0).unwrap_err(), 6113), "phone join refused on the gated arena");
    assert!(custom(&t.set_gate(0, 0).unwrap_err(), 6113), "set_gate(0) with agent_mask 0xFFF");
    // the plan, one transaction
    let ixs = realtime_ixs(&t);
    let k = t.auth.insecure_clone();
    t.send(&ixs, &[&k]).unwrap();
    let a = t.arena_data();
    assert_eq!((a[A_STATUS], a[G_MODE], u16at(&a, G_AGENTS), u16at(&a, A_HUMAN_MASK), a[G_OVER]), (AS_DONE, 0, 0, 0, 0));
    assert_eq!((pk(&a, A_MATCH), u32at(&a, G_WINDOW)), (old_m, win), "match pointer and window unchanged");
    assert_eq!(t.match_data()[M_STATUS], ST_COMPLETED, "the old Match is untouched");
    // between matches: nothing to join (BadArenaState 6025, the relay's "Wait for the next lobby"), no gate refusal
    let e = t.human_join(0).unwrap_err();
    assert!(custom(&e, 6025) && !custom(&e, 6113), "{e}");
    // the next host's lobby: realtime, a phone takes a former agent seat
    t.create_dealt([31; 32]);
    t.open_lobby();
    let a = t.arena_data();
    assert_eq!((a[A_STATUS], a[G_MODE]), (AS_LOBBY, 0));
    t.human_join(0).unwrap();
    t.human_join(11).unwrap();
    assert_eq!(u16at(&t.arena_data(), A_HUMAN_MASK), 0x801);
    println!("A12: gated DONE (agents 0xFFF) -> one tx [open_lobby, set_gate(0), end_sim] -> realtime DONE; next lobby joinable");
}
