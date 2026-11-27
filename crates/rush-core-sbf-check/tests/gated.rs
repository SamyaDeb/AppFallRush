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

    /// `start_final(slots)` (same accounts as `start_sim`): on a gated arena the v1.1 `final_only` start.
    pub fn start_final(&mut self, slots: [u8; 3]) -> Result<(u64, Vec<String>), String> {
        let auth = self.auth.pubkey();
        let mut data = d8("global", "start_final").to_vec();
        data.extend_from_slice(&slots);
        self.auth_ix(data, vec![ro(auth), w(self.arena), w(self.world), w(self.m), ro(self.maps[4])])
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
        if let Some(dq) = self.dq {
            metas.push(ro(dq));
        }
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
    pub const BUY_DROP: u8 = 9;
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
        for k in 0..6u64 {
            let target = if k < 5 { markets[k as usize] } else { dq };
            let (cfg, arena) = (self.config, self.arena);
            self.econ(&a, op::INIT_ECON, ARENA_ID as u64, k, vec![ro(cfg), ro(arena), w(target), ro(SYS)]).unwrap();
        }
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
                r.drop = Some((p.drop_kind, nat.tick + 1 + rush_core::drops::TELEGRAPH));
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
    // seeds 1..=6 (W3_SEED=n for one). Seed 7 stops at tick 1,408: a tick no crank can finish (rush-core route
    // planning off the work meter, A3 §8.5, docs/proof/a3/stall-core-request.md), as W2 seed 1 does at 1,249.
    let seeds: Vec<u64> = match std::env::var("W3_SEED").ok().and_then(|v| v.parse::<u64>().ok()) {
        Some(s) => vec![s],
        None => (1..=6).collect(),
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
    // join_agent on a human's slot → NotAgentSeat
    let mut t = T::new();
    t.new_match([4; 32]);
    t.set_gate(1, 0).unwrap();
    let human = Keypair::new();
    t.svm.airdrop(&human.pubkey(), 1_000_000_000).unwrap();
    let mut data = d8("global", "join_lobby").to_vec();
    data.extend_from_slice(&[3, 0]);
    data.extend_from_slice(human.pubkey().as_ref());
    let ix = Instruction { program_id: PID, accounts: vec![AccountMeta::new_readonly(human.pubkey(), true), w(t.arena), w(t.inputs[3]), ro(PID)], data };
    t.send(&[ix], &[&human]).unwrap();
    assert!(custom(&t.join_agent(3, &Keypair::new().pubkey()).unwrap_err(), 6102), "human slot");
    println!("invalid intent {bad:?} → AUTO; join_agent on a human slot → 6102");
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
