//! Phase E Ghost Duels (FIN-03 D-A, FIN-04, FIN-06) on the real `fall_rush_arena.so` (LiteSVM 0.9.1), against the same
//! Duel runs stepped natively (rush-core, `step_slice` at `SLICE_WORK`).
//!
//! LiteSVM has one ledger, so it stands for both layers the way tests/econ.rs and tests/gated.rs do: Solana-side ops
//! (GHOST, PREPARE, BUF_PREPARE, CLOSE) and ER-side ops (OPEN … SETTLE, UNDELEGATE) run on the same accounts, the
//! delegated balances (`["chips", wallet]`, kind 6) read as this program's (their ER view), and the Magic program is a
//! stand-in executable (rush_core_sbf_check.so at its id): UNDELEGATE gets past the program's checks into the Magic
//! CPI. `delegate_sim` kinds 9 / 10 are exercised up to the delegation program CPI (not in LiteSVM).
//! Build first (heavy): `cargo build-sbf --features arena` → `programs/target/deploy/fall_rush_arena.so`, and
//! `cargo build-sbf` of rush-core-sbf-check (the Magic stand-in).
//! Run: `cargo test --offline --release -p rush-core-sbf-check --test duel -- --nocapture --test-threads 1`.

use litesvm::LiteSVM;
use rush_core::input::InputCmd;
use rush_core::mapblob::MapView;
use rush_core::world::{pf, StepEvents, World, MAX_PLAYERS};
use solana_sdk::account::Account;
use solana_sdk::clock::Clock;
use solana_sdk::hash::hashv;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::message::Message;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::Transaction;

pub const PID: Pubkey = Pubkey::from_str_const("7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4");
const SYS: Pubkey = Pubkey::from_str_const("11111111111111111111111111111111");
const MAGIC_PROGRAM: Pubkey = Pubkey::from_str_const("Magic11111111111111111111111111111111111111");
const MAGIC_CONTEXT: Pubkey = Pubkey::from_str_const("MagicContext1111111111111111111111111111111");
const DELEGATION: Pubkey = Pubkey::from_str_const("DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh");
const MAP_FILES: [&str; 5] = ["BlockPartyDash", "GooTower", "StarScramble", "CrumbleShelf", "Lobby"];
const SEG: u32 = 300;
const LADDER: [u32; 4] = [6000, 4500, 2250, 1000];
const BOND: u64 = 10_000_000;
const WINDOW_S: i64 = 600;
const EXTEND_S: i64 = 60;

// DuelEscrow offsets (account data, after the 8-byte discriminator)
const D: usize = 8;
const D_FORGER: usize = D + 128;
const D_CPS: usize = D + 192;
const D_T0: usize = D + 6892;
const D_OUT_TICK: usize = D + 6900;
const D_VERIFIED: usize = D + 6916;
const D_STATUS: usize = D + 6920;
const D_N_CP: usize = D + 6921;
const D_OUT: usize = D + 6923;
const D_OPEN_CHAL: usize = D + 6925;
const DUEL_SPACE: usize = 6944;
// World buffer
const B_LEN: usize = 72;
const B_K: usize = 76;
const B_PART: usize = 77;
const B_SEG_DONE: usize = 80;
const B_BOND_TO: usize = 96;
const B_HDR: usize = 128;
// ChipBalance
const C_BALANCE: usize = 40;

mod st {
    pub const PREPARED: u8 = 0;
    pub const OPEN: u8 = 1;
    pub const SUBMITTED: u8 = 2;
    pub const FORGED: u8 = 3;
    pub const WON: u8 = 4;
    pub const LOST: u8 = 5;
    pub const FORFEIT: u8 = 6;
}
mod op {
    pub const WRITE_LOG: u8 = 0;
    pub const WRITE_WORLD: u8 = 1;
    pub const SUBMIT: u8 = 2;
    pub const CHALLENGE: u8 = 3;
    pub const VERIFY: u8 = 4;
    pub const SETTLE: u8 = 5;
    pub const GHOST: u8 = 6;
    pub const OPEN: u8 = 7;
    pub const PREPARE: u8 = 8;
    pub const BUF_PREPARE: u8 = 9;
    pub const UNDELEGATE: u8 = 12;
    pub const CLOSE: u8 = 13;
}
// ArenaError codes (gate.rs: 6100 + index)
const E_BAD_ARG: u32 = 6117;
const E_STATE: u32 = 6118;
const E_CHECKPOINT: u32 = 6120;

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
fn signer(k: Pubkey, writable: bool) -> AccountMeta {
    AccountMeta { pubkey: k, is_signer: true, is_writable: writable }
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
fn sha(b: &[u8]) -> [u8; 32] {
    hashv(&[b]).to_bytes()
}
fn custom(e: &str, code: u32) -> bool {
    e.contains(&format!("Custom({code})"))
}
fn chips_of(w: &Pubkey) -> Pubkey {
    pda(&[b"chips", w.as_ref()])
}

struct Sha;
impl rush_core::world::Hasher for Sha {
    fn sha256(&mut self, parts: &[&[u8]]) -> [u8; 32] {
        hashv(parts).to_bytes()
    }
}

fn bytes(w: &World) -> Vec<u8> {
    let mut b = [0u8; 2048];
    let n = w.to_bytes(&mut b);
    b[..n].to_vec()
}

/// The human's command at tick `t` after cp[0] for input script `s`:
/// 0 stands (a jump every 120 ticks, a nudge every 400); 1 small squares with jumps; 2 stands, then walks off late.
fn script(s: u8, t: u32) -> [u8; 4] {
    match s {
        0 => [if t % 400 < 20 { 40u8 } else { 0 }, 0, (t % 120 == 60) as u8, 0],
        1 => {
            let d = [(30i8, 0i8), (0, 30), (-30, 0), (0, -30)][(t / 40 % 4) as usize];
            [d.0 as u8, d.1 as u8, (t % 90 == 0) as u8, 0]
        }
        _ => [if t > 700 { 100 } else { 0 }, 0, (t % 150 == 75) as u8, 64],
    }
}
fn cmd(b: [u8; 4]) -> InputCmd {
    InputCmd { move_x: b[0] as i8, move_y: b[1] as i8, buttons: b[2], cam_yaw: (b[3] as u16) << 8 }
}
fn rle(s: u8, ticks: u32) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut t = 1;
    while t <= ticks {
        let c = script(s, t);
        let mut n = 1u32;
        while t + n <= ticks && script(s, t + n) == c && n < 65535 {
            n += 1;
        }
        out.extend_from_slice(&(n as u16).to_le_bytes());
        out.extend_from_slice(&c);
        t += n;
    }
    out
}

/// The Duel World at cp[0], as `duel::duel_world` builds it.
fn duel_world(lobby: &[u8], seed: &[u8; 32], slots: [u8; 3], human: usize) -> Box<World> {
    let v = MapView::new(lobby).unwrap();
    let mut w = Box::new(World::new(&v, 30));
    w.reset(&v, 30);
    let rh = sha(b"fallrush-duel-roster-v1");
    let alive = (1u16 << slots[0]) | (1u16 << slots[1]) | (1u16 << slots[2]);
    rush_core::rules::director::start_final(&mut w, &v, seed, 12, &rh, alive, &[0; 12], &mut Sha);
    for p in w.players.iter_mut() {
        p.flags &= !pf::BOT;
    }
    w.players[human].flags |= pf::DUEL;
    w
}

/// A Duel: the champion's seed, Final seats and slot (docs/proof/a3/p2/dumps, gate 0), and the human's script.
#[derive(Clone, Copy)]
struct Case {
    seed: [u8; 32],
    slots: [u8; 3],
    human: usize,
    script: u8,
}
const fn seed(b: u8) -> [u8; 32] {
    let mut s = [0u8; 32];
    s[0] = b;
    s
}
/// w2-seed3: seats 7, 8, 9, champion 9; w2-seed4: seats 4, 5, 6, champion 6.
const CASE0: Case = Case { seed: seed(3), slots: [7, 8, 9], human: 9, script: 0 };
const CASES: [Case; 3] = [CASE0, Case { seed: seed(3), slots: [7, 8, 9], human: 9, script: 1 }, Case { seed: seed(4), slots: [4, 5, 6], human: 6, script: 2 }];

struct Run {
    case: Case,
    cps: Vec<Vec<u8>>,
    /// The native World after every tick (index = ticks after cp[0]).
    all: Vec<Vec<u8>>,
    ticks: u32,
    last: Box<World>,
}

fn blobs() -> Vec<Vec<u8>> {
    MAP_FILES.iter().map(|f| std::fs::read(root().join(format!("maps/{f}.mapblob"))).unwrap()).collect()
}

fn native(case: Case) -> Run {
    let blobs = blobs();
    let mut w = duel_world(&blobs[4], &case.seed, case.slots, case.human);
    let fv = MapView::new(&blobs[3]).unwrap();
    let params = rush_core::config::MovementParams::default();
    let (mut cps, mut all) = (vec![bytes(&w)], vec![bytes(&w)]);
    let mut t = 0u32;
    loop {
        if rush_core::rules::director::needs_map(&w).is_some() {
            rush_core::rules::director::load_round(&mut w, &fv, &mut Sha);
        }
        let mut inputs = [None; MAX_PLAYERS];
        inputs[case.human] = Some(cmd(script(case.script, t + 1)));
        let mut sc = rush_core::collide::Scene::new(fv);
        let mut ev = StepEvents::default();
        let mut from = 0u8;
        loop {
            ev.n = 0;
            from = rush_core::world::step_slice(&mut w, &inputs, &fv, &params, &mut Sha, &mut ev, &mut sc, from, rush_core::world::SLICE_WORK);
            if from == 0 {
                break;
            }
        }
        t += 1;
        all.push(bytes(&w));
        let done = w.dir.round == 4 && w.round.has_result;
        if t % SEG == 0 || done {
            cps.push(bytes(&w));
        }
        if done {
            let last = Box::new(World::from_bytes(cps.last().unwrap()).unwrap());
            return Run { case, cps, all, ticks: t, last };
        }
        assert!(t < 4000, "the Final never ended");
    }
}

struct S {
    svm: LiteSVM,
    auth: Keypair,
    runner: Keypair,
    config: Pubkey,
    maps: [Pubkey; 5],
    blobs: Vec<Vec<u8>>,
    ghost: Pubkey,
    duel: Pubkey,
    txs: u32,
}

#[derive(Default, Debug)]
struct Seg {
    txs: u32,
    landed: u32,
    resent: u32,
    cu_max: u64,
    per_budget: [u64; 4],
    /// The chain World at the segment's end compared byte for byte with native (from the simulated post-state).
    compared: u32,
}

impl S {
    fn new() -> S {
        let mut cb = solana_compute_budget::compute_budget::ComputeBudget::new_with_defaults(false, false);
        cb.compute_unit_limit = 1_400_000;
        let mut svm = LiteSVM::new().with_compute_budget(cb);
        svm.add_program(PID, &std::fs::read(root().join("programs/target/deploy/fall_rush_arena.so")).expect("build the arena .so first")).unwrap();
        svm.add_program(MAGIC_PROGRAM, &std::fs::read(root().join("crates/target/deploy/rush_core_sbf_check.so")).expect("cargo build-sbf of rush-core-sbf-check")).unwrap();
        let mut clk: Clock = svm.get_sysvar();
        clk.unix_timestamp = 1_795_000_000;
        svm.set_sysvar(&clk);
        let auth = Keypair::new();
        let runner = Keypair::new();
        svm.airdrop(&auth.pubkey(), 100_000_000_000).unwrap();
        svm.airdrop(&runner.pubkey(), 100_000_000_000).unwrap();
        // GameConfig written directly (as tests/gated.rs)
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
        let blobs = blobs();
        let maps: [Pubkey; 5] = core::array::from_fn(|_| Pubkey::new_unique());
        for (k, body) in blobs.iter().enumerate() {
            let mut d = vec![0u8; 80];
            d[..8].copy_from_slice(b"FRMAPBLB");
            d[8..40].copy_from_slice(auth.pubkey().as_ref());
            d[40..44].copy_from_slice(&(body.len() as u32).to_le_bytes());
            d[44] = 1;
            d[45] = if k < 4 { k as u8 } else { 254 };
            d.extend_from_slice(body);
            svm.set_account(maps[k], Account { lamports: 100_000_000, data: d, owner: PID, executable: false, rent_epoch: 0 }).unwrap();
        }
        let mut s = S { svm, auth, runner, config, maps, blobs, ghost: Pubkey::default(), duel: Pubkey::default(), txs: 0 };
        let (rk, ak) = (s.runner.pubkey(), s.auth.pubkey());
        s.set_chips(&rk, 1000);
        // the house Duel pool: the game authority's own chips
        s.set_chips(&ak, 1000);
        s
    }
    /// A `["chips", wallet]` ChipBalance as the ER sees a delegated one (this program's).
    fn set_chips(&mut self, wallet: &Pubkey, balance: u64) {
        let mut c = d8("account", "ChipBalance").to_vec();
        c.extend_from_slice(wallet.as_ref());
        c.extend_from_slice(&balance.to_le_bytes());
        c.extend_from_slice(&[0u8; 56]);
        self.svm.set_account(chips_of(wallet), Account { lamports: 10_000_000, data: c, owner: PID, executable: false, rent_epoch: 0 }).unwrap();
    }
    fn balance(&self, wallet: &Pubkey) -> u64 {
        u64at(&self.svm.get_account(&chips_of(wallet)).unwrap().data, C_BALANCE)
    }
    fn runner_chips(&self) -> u64 {
        self.balance(&self.runner.pubkey())
    }
    fn house(&self) -> u64 {
        self.balance(&self.auth.pubkey())
    }
    fn lamports(&self, k: &Pubkey) -> u64 {
        self.svm.get_account(k).map(|a| a.lamports).unwrap_or(0)
    }
    fn buf(&self, owner: &Pubkey) -> Pubkey {
        pda(&[b"dbuf", self.duel.as_ref(), owner.as_ref()])
    }
    fn buf_data(&self, owner: &Pubkey) -> Vec<u8> {
        self.svm.get_account(&self.buf(owner)).unwrap().data
    }
    fn warp(&mut self, secs: i64) {
        let mut clk: Clock = self.svm.get_sysvar();
        clk.unix_timestamp += secs;
        self.svm.set_sysvar(&clk);
    }
    fn send(&mut self, data: Vec<u8>, metas: Vec<AccountMeta>, who: &Keypair) -> Result<u64, String> {
        let ix = Instruction { program_id: PID, accounts: metas, data };
        let tx = Transaction::new(&[who], Message::new(&[ix], Some(&who.pubkey())), self.svm.latest_blockhash());
        self.txs += 1;
        let r = self.svm.send_transaction(tx).map(|m| m.compute_units_consumed).map_err(|e| format!("{:?} {}", e.err, e.meta.logs.join(" | ").chars().rev().take(500).collect::<String>().chars().rev().collect::<String>()));
        self.svm.expire_blockhash();
        r
    }
    fn data(&self) -> Vec<u8> {
        self.svm.get_account(&self.duel).unwrap().data
    }
    fn ix_data(op: u8, a: u32, payload: &[u8]) -> Vec<u8> {
        let mut d = d8("global", "duel_op").to_vec();
        d.push(op);
        d.extend_from_slice(&a.to_le_bytes());
        d.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        d.extend_from_slice(payload);
        d
    }
    /// `duel_op(op, a, data)`: [signer, target, remaining…].
    fn op_on(&mut self, target: Pubkey, op: u8, a: u32, payload: &[u8], rem: Vec<AccountMeta>, who: &Keypair) -> Result<u64, String> {
        let mut metas = vec![signer(who.pubkey(), true), w(target)];
        metas.extend(rem);
        self.send(S::ix_data(op, a, payload), metas, who)
    }
    fn op(&mut self, op: u8, a: u32, payload: &[u8], rem: Vec<AccountMeta>, who: &Keypair) -> Result<u64, String> {
        let t = self.duel;
        self.op_on(t, op, a, payload, rem, who)
    }
    /// The post-state data of `keys` if `duel_op(op, a)` on the duel ran now (simulated, nothing committed).
    fn simulate(&self, op: u8, a: u32, rem: Vec<AccountMeta>, who: &Keypair, keys: &[Pubkey]) -> Option<Vec<Vec<u8>>> {
        use solana_sdk::account::ReadableAccount;
        let mut metas = vec![signer(who.pubkey(), true), w(self.duel)];
        metas.extend(rem);
        let ix = Instruction { program_id: PID, accounts: metas, data: S::ix_data(op, a, &[]) };
        let tx = Transaction::new(&[who], Message::new(&[ix], Some(&who.pubkey())), self.svm.latest_blockhash());
        let sim = self.svm.simulate_transaction(tx).ok()?;
        keys.iter().map(|k| sim.post_accounts.iter().find(|(x, _)| x == k).map(|(_, a)| a.data().to_vec())).collect()
    }
    fn set_ghost_as(&mut self, who: &Keypair, ft: [u8; 32], case: Case, ghost_ticks: u32) -> Result<u64, String> {
        let map_hash = hashv(&[&sha(&self.blobs[4]), &sha(&self.blobs[3])]).to_bytes();
        let mut d = ft.to_vec();
        d.extend_from_slice(&map_hash);
        d.extend_from_slice(&case.seed);
        d.extend_from_slice(&ghost_ticks.to_le_bytes());
        d.extend_from_slice(&case.slots);
        d.push(case.human as u8);
        self.ghost = pda(&[b"ghost", &ft]);
        let (config, ghost) = (self.config, self.ghost);
        self.op_on(ghost, op::GHOST, 0, &d, vec![ro(config), ro(SYS)], who)
    }
    /// Solana: PREPARE the escrow (id), BUF_PREPARE the runner's buffer; then (ER) OPEN with `stake`.
    fn open(&mut self, id: u64, stake: u64) -> Result<u64, String> {
        let rk = self.runner.pubkey();
        self.duel = pda(&[b"duel", rk.as_ref(), &id.to_le_bytes()]);
        let runner = self.runner.insecure_clone();
        self.op(op::PREPARE, 0, &id.to_le_bytes(), vec![ro(SYS)], &runner)?;
        assert_eq!(self.data()[D_STATUS], st::PREPARED);
        self.prepare_buf(&runner)?;
        let (ghost, maps, ak) = (self.ghost, self.maps, self.auth.pubkey());
        self.op(op::OPEN, 0, &stake.to_le_bytes(), vec![ro(ghost), w(chips_of(&rk)), w(chips_of(&ak)), ro(maps[4]), ro(maps[3])], &runner)
    }
    fn prepare_buf(&mut self, who: &Keypair) -> Result<u64, String> {
        let b = self.buf(&who.pubkey());
        self.op(op::BUF_PREPARE, 0, &[], vec![w(b), ro(SYS)], who)
    }
    fn write(&mut self, region: u8, payload: &[u8], who: &Keypair) -> Result<(), String> {
        let rem = if region == op::WRITE_WORLD { vec![w(self.buf(&who.pubkey()))] } else { vec![] };
        for (i, c) in payload.chunks(900).enumerate() {
            self.op(region, (i * 900) as u32, c, rem.clone(), who)?;
        }
        Ok(())
    }
    /// Log + last World + SUBMIT (cps = cp[1..], the last one = sha256(`last_world`)).
    fn submit(&mut self, r: &Run, last_world: &[u8]) -> Result<u64, String> {
        let runner = self.runner.insecure_clone();
        self.write(op::WRITE_LOG, &rle(r.case.script, r.ticks), &runner)?;
        self.write(op::WRITE_WORLD, last_world, &runner)?;
        let mut cps = Vec::new();
        for c in &r.cps[1..r.cps.len() - 1] {
            cps.extend_from_slice(&sha(c));
        }
        cps.extend_from_slice(&sha(last_world));
        let b = self.buf(&runner.pubkey());
        self.op(op::SUBMIT, r.ticks, &cps, vec![w(b)], &runner)
    }
    /// BUF_PREPARE (Solana; the bond deposited) + WRITE_WORLD + CHALLENGE k.
    fn challenge(&mut self, k: u8, world: &[u8], who: &Keypair) -> Result<u64, String> {
        if self.svm.get_account(&self.buf(&who.pubkey())).is_none_or(|a| a.owner != PID) {
            self.prepare_buf(who)?;
        }
        self.write(op::WRITE_WORLD, world, who)?;
        let b = self.buf(&who.pubkey());
        self.op(op::CHALLENGE, k as u32, &[], vec![w(b)], who)
    }
    /// One VERIFY transaction of `chal`'s challenge at `budget`.
    fn verify_once(&mut self, chal: &Pubkey, budget: u32, who: &Keypair) -> Result<u64, String> {
        let (maps, cb) = (self.maps, self.buf(chal));
        self.op(op::VERIFY, budget, &[], vec![ro(maps[4]), ro(maps[3]), w(cb)], who)
    }
    fn verify(&mut self, chal: &Pubkey, ladder: &[u32], who: &Keypair) -> Seg {
        self.verify_vs(chal, ladder, who, None)
    }
    /// VERIFY until `chal`'s challenge closes, from the top of `ladder` after every landed transaction; with `nat`
    /// (the native Worlds by tick) the closing transaction's buffer World is compared with native (simulated first).
    fn verify_vs(&mut self, chal: &Pubkey, ladder: &[u32], who: &Keypair, nat: Option<&[Vec<u8>]>) -> Seg {
        let mut g = Seg::default();
        let mut rung = 0;
        let (maps, cb) = (self.maps, self.buf(chal));
        loop {
            let bd = self.buf_data(chal);
            let k = bd[B_K] as usize;
            if k == 0 {
                return g;
            }
            let b = ladder[rung];
            let rem = vec![ro(maps[4]), ro(maps[3]), w(cb)];
            if let Some(nat) = nat {
                if let Some(post) = self.simulate(op::VERIFY, b, rem.clone(), who, &[cb]) {
                    if post[0][B_K] == 0 {
                        let n = u32at(&post[0], B_LEN) as usize;
                        let tick = ((k - 1) * SEG as usize + SEG as usize).min(nat.len() - 1);
                        assert_eq!(&post[0][B_HDR..B_HDR + n], &nat[tick][..], "chain World = native at the segment's end (tick {tick})");
                        g.compared += 1;
                    }
                }
            }
            let done0 = (u32at(&bd, B_SEG_DONE), bd[B_PART]);
            g.txs += 1;
            match self.op(op::VERIFY, b, &[], rem, who) {
                Ok(cu) => {
                    g.landed += 1;
                    g.cu_max = g.cu_max.max(cu);
                    let bi = LADDER.iter().position(|&x| x == b).unwrap();
                    g.per_budget[bi] = g.per_budget[bi].max(cu);
                    let bd2 = self.buf_data(chal);
                    if bd2[B_K] != 0 {
                        assert!((u32at(&bd2, B_SEG_DONE), bd2[B_PART]) != done0, "no progress");
                    }
                    rung = 0;
                }
                Err(e) => {
                    g.resent += 1;
                    assert!(e.contains("ComputationalBudgetExceeded") || e.contains("exceeded"), "verify failed: {e}");
                    rung += 1;
                    assert!(rung < ladder.len(), "the lowest budget failed");
                }
            }
        }
    }
    fn settle(&mut self, forger: Option<&Pubkey>) -> Result<u64, String> {
        let payer = self.funded();
        let (ghost, rk, ak) = (self.ghost, self.runner.pubkey(), self.auth.pubkey());
        let mut rem = vec![ro(ghost), w(chips_of(&rk)), w(chips_of(&ak))];
        if let Some(f) = forger {
            rem.push(w(chips_of(f)));
        }
        self.op(op::SETTLE, 0, &[], rem, &payer)
    }
    fn funded(&mut self) -> Keypair {
        let k = Keypair::new();
        self.svm.airdrop(&k.pubkey(), 10_000_000_000).unwrap();
        k
    }
    fn undelegate_ok(&mut self, target: Pubkey, rem: Vec<AccountMeta>, who: &Keypair) {
        let mut v = vec![w(MAGIC_CONTEXT), ro(MAGIC_PROGRAM)];
        v.extend(rem);
        let e = self.op_on(target, op::UNDELEGATE, 0, &[], v, who);
        assert!(e.is_ok() || e.as_ref().unwrap_err().contains(&MAGIC_PROGRAM.to_string()), "UNDELEGATE reached the Magic CPI: {e:?}");
    }
}

/// Gate 1: one 300-tick segment (the ladder from 6000) and one at budget 1000 only; chain World = native.
#[test]
fn gate1_open_submit_challenge_verify_one_segment() {
    let r = native(CASE0);
    println!("native Duel run: {} ticks after cp[0], {} checkpoints, human out {} at tick {}", r.ticks, r.cps.len(), r.last.players[r.case.human].r.has(rush_core::rules::sf::OUT), r.last.players[r.case.human].r.out_tick);
    assert!(r.cps.len() >= 3, "need a full 300-tick segment");
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    s.set_ghost_as(&a, [7; 32], CASE0, 9660 - 7425).unwrap();
    let cu = s.open(1, 0).unwrap();
    let a = s.data();
    assert_eq!(a.len(), DUEL_SPACE);
    assert_eq!(a[D_STATUS], st::OPEN);
    assert_eq!(&a[D_CPS..D_CPS + 32], &sha(&r.cps[0]), "cp[0] built by the program = native");
    println!("OPEN: {cu} CU, cp[0] = native (World tick {})", u32at(&a, D_T0));
    let cu = s.submit(&r, r.cps.last().unwrap()).unwrap();
    let a = s.data();
    assert_eq!(a[D_STATUS], st::SUBMITTED);
    assert_eq!(a[D_N_CP] as usize, r.cps.len());
    assert_eq!(a[D_OUT] == 1, r.last.players[r.case.human].r.has(rush_core::rules::sf::OUT));
    assert_eq!(u32at(&a, D_OUT_TICK), r.last.players[r.case.human].r.out_tick, "result read from the last World");
    println!("SUBMIT: {cu} CU");
    for (k, ladder) in [(2u8, &LADDER[..]), (1u8, &LADDER[3..])] {
        let ch = s.funded();
        let tx0 = s.txs;
        s.challenge(k, &r.cps[k as usize - 1], &ch).unwrap();
        let g = s.verify_vs(&ch.pubkey(), ladder, &ch, Some(&r.all));
        assert_eq!(s.data()[D_STATUS], st::SUBMITTED, "segment {k} reproduced: the run stands");
        assert_eq!(g.compared, 1);
        let txs = s.txs - tx0;
        println!("segment {k} (ladder {ladder:?}): {txs} tx incl. BUF_PREPARE + 3 uploads + CHALLENGE; verify {} landed, {} resent; max CU {}; World = native", g.landed, g.resent, g.cu_max);
        if k == 2 {
            assert!(txs <= 40, "segment {k} (ladder): {txs} transactions > 40");
        } else {
            assert!(g.cu_max <= 1_000_000, "landed slice at budget 1000: {} CU > 1.0M", g.cu_max);
        }
    }
    assert_eq!(u32at(&s.data(), D_VERIFIED), 2);
}

/// FIN-06 #6: every segment of 3 logs (two scripts on w2-seed3, one on w2-seed4; the last segment holds the human's
/// fall and the Final's end), each re-run twice: with the ladder from 6000 and at budget 1000 only. Worst CU and
/// transaction counts are printed; the bars (≤ 1.0M CU at 1000, ≤ 40 tx with the ladder) are asserted.
#[test]
fn ladder_on_every_segment_of_three_logs() {
    let (mut worst_1000, mut worst_tx_ladder, mut worst_tx_1000, mut worst_ladder_cu) = (0u64, 0u32, 0u32, 0u64);
    for (ci, case) in CASES.iter().enumerate() {
        let r = native(*case);
        let mut s = S::new();
        let a = s.auth.insecure_clone();
        s.set_ghost_as(&a, [20 + ci as u8; 32], *case, 100).unwrap();
        s.open(10 + ci as u64, 0).unwrap();
        s.submit(&r, r.cps.last().unwrap()).unwrap();
        let n = r.cps.len() - 1;
        let mut line = format!("log {ci} (seed {}, script {}): {} ticks, {n} segments:", case.seed[0], case.script, r.ticks);
        for k in 1..=n as u8 {
            for (li, ladder) in [&LADDER[..], &LADDER[3..]].into_iter().enumerate() {
                let ch = s.funded();
                s.warp(1);
                let tx0 = s.txs;
                s.challenge(k, &r.cps[k as usize - 1], &ch).unwrap();
                let g = s.verify_vs(&ch.pubkey(), ladder, &ch, Some(&r.all));
                let txs = s.txs - tx0;
                assert_eq!(s.data()[D_STATUS], st::SUBMITTED);
                assert_eq!(g.compared, 1);
                if li == 0 {
                    worst_tx_ladder = worst_tx_ladder.max(txs);
                    worst_ladder_cu = worst_ladder_cu.max(g.cu_max);
                    line += &format!(" s{k} ladder {txs} tx (resent {}, max {} CU)", g.resent, g.cu_max);
                } else {
                    worst_tx_1000 = worst_tx_1000.max(txs);
                    worst_1000 = worst_1000.max(g.cu_max);
                    line += &format!(" / @1000 {txs} tx (max {} CU);", g.cu_max);
                }
            }
        }
        println!("{line}");
    }
    println!("WORST: budget 1000 {worst_1000} CU, {worst_tx_1000} tx per segment; ladder {worst_ladder_cu} CU, {worst_tx_ladder} tx per segment (all chain Worlds = native at every segment end)");
    assert!(worst_1000 <= 1_000_000, "landed slice at budget 1000: {worst_1000} CU");
    assert!(worst_tx_ladder <= 40, "{worst_tx_ladder} tx per segment with the ladder");
}

/// FIN-06 #2: WON pays the stake back plus the payout locked from the house pool at OPEN; LOST pays both to the pool.
/// A completed VERIFY extends the challenge window to now + 60 s. CLOSE after UNDELEGATE returns the rent and bond.
#[test]
fn settle_pays_from_the_house_pool() {
    let r = native(CASE0);
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    // the ghost fell 50 ticks after RUSH: the human outlasts it
    s.set_ghost_as(&a, [8; 32], CASE0, 50).unwrap();
    s.open(2, 100).unwrap();
    assert_eq!((s.runner_chips(), s.house()), (900, 900), "stake debited, payout locked from the pool");
    s.submit(&r, r.cps.last().unwrap()).unwrap();
    assert!(custom(&s.settle(None).unwrap_err(), E_STATE), "settle waits for the challenge window");
    let ch = s.funded();
    let rk = s.runner.pubkey();
    let l_run = s.lamports(&rk);
    s.challenge(2, &r.cps[1], &ch).unwrap();
    // the VERIFY that completes 10 s before the window's end pushes it to now + 60 s
    s.warp(WINDOW_S - 10);
    s.verify(&ch.pubkey(), &LADDER, &ch);
    assert_eq!(s.data()[D_STATUS], st::SUBMITTED);
    assert_eq!(&s.buf_data(&ch.pubkey())[B_BOND_TO..B_BOND_TO + 32], rk.as_ref(), "a reproduced segment's bond goes to the runner");
    s.warp(20);
    assert!(custom(&s.settle(None).unwrap_err(), E_STATE), "the window was extended by the completed VERIFY");
    s.warp(EXTEND_S);
    s.settle(None).unwrap();
    assert_eq!(s.data()[D_STATUS], st::WON);
    assert_eq!((s.runner_chips(), s.house()), (1100, 900), "WON: stake + payout to the runner");
    assert!(custom(&s.settle(None).unwrap_err(), E_STATE), "settled once");
    // UNDELEGATE (ER) then CLOSE (Solana): the challenger's buffer pays the bond to the runner; the escrow closes
    let (cb, duel, chk) = (s.buf(&ch.pubkey()), s.duel, ch.pubkey());
    s.undelegate_ok(cb, vec![ro(duel)], &ch);
    s.op_on(cb, op::CLOSE, 0, &[], vec![ro(duel), w(chk), w(rk)], &ch).unwrap();
    assert_eq!(s.lamports(&rk), l_run + BOND, "bond to the runner");
    assert_eq!(s.lamports(&cb), 0);
    s.undelegate_ok(duel, vec![], &ch);
    let (dl, l1) = (s.lamports(&duel), s.lamports(&rk));
    s.op(op::CLOSE, 0, &[], vec![w(rk)], &ch).unwrap();
    assert_eq!(s.lamports(&rk), l1 + dl, "CLOSE: the escrow's rent to the runner");
    // LOST: a ghost that outlasted the human; both to the pool
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    s.set_ghost_as(&a, [9; 32], CASE0, 3600).unwrap();
    s.open(3, 100).unwrap();
    s.submit(&r, r.cps.last().unwrap()).unwrap();
    s.warp(WINDOW_S + 1);
    s.settle(None).unwrap();
    assert_eq!(s.data()[D_STATUS], st::LOST);
    assert_eq!((s.runner_chips(), s.house()), (900, 1100), "LOST: stake + payout to the pool");
}

/// FIN-06 #2: a pool below the stake (or empty) refuses OPEN, so a payout is never minted; a stake of 0 needs none.
#[test]
fn open_refused_when_the_pool_cannot_cover_the_payout() {
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    let ak = a.pubkey();
    s.set_chips(&ak, 99);
    s.set_ghost_as(&a, [10; 32], CASE0, 50).unwrap();
    let e = s.open(4, 100).unwrap_err();
    assert!(e.contains("InsufficientChips"), "{e}");
    assert_eq!((s.runner_chips(), s.house()), (1000, 99), "nothing moved");
    s.set_chips(&ak, 0);
    let (ghost, maps, rk) = (s.ghost, s.maps, s.runner.pubkey());
    let runner = s.runner.insecure_clone();
    let rem = vec![ro(ghost), w(chips_of(&rk)), w(chips_of(&ak)), ro(maps[4]), ro(maps[3])];
    assert!(s.op(op::OPEN, 0, &1u64.to_le_bytes(), rem.clone(), &runner).unwrap_err().contains("InsufficientChips"), "empty pool");
    s.op(op::OPEN, 0, &0u64.to_le_bytes(), rem, &runner).unwrap();
    assert_eq!(s.data()[D_STATUS], st::OPEN);
}

/// Gate 3: a forged checkpoint is refused (challenge World ≠ cp[k-1]; a last World ≠ cp[last]).
#[test]
fn forged_checkpoint_refused() {
    let r = native(CASE0);
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    s.set_ghost_as(&a, [11; 32], CASE0, 50).unwrap();
    s.open(5, 0).unwrap();
    let runner = s.runner.insecure_clone();
    s.write(op::WRITE_LOG, &rle(0, r.ticks), &runner).unwrap();
    s.write(op::WRITE_WORLD, r.cps.last().unwrap(), &runner).unwrap();
    let mut cps = Vec::new();
    for c in &r.cps[1..] {
        cps.extend_from_slice(&sha(c));
    }
    let n = cps.len();
    cps[n - 1] ^= 1;
    let b = s.buf(&runner.pubkey());
    assert!(custom(&s.op(op::SUBMIT, r.ticks, &cps, vec![w(b)], &runner).unwrap_err(), E_CHECKPOINT), "last World != cp[last]");
    s.submit(&r, r.cps.last().unwrap()).unwrap();
    let ch = s.funded();
    assert!(custom(&s.challenge(2, &r.cps[0], &ch).unwrap_err(), E_CHECKPOINT));
    let mut bad = r.cps[1].clone();
    bad[100] ^= 1;
    assert!(custom(&s.challenge(2, &bad, &ch).unwrap_err(), E_CHECKPOINT));
    assert_eq!(s.data()[D_OPEN_CHAL], 0);
}

/// Gate 3: no log by the duel window → no submit, and settle forfeits (stake + payout to the pool).
#[test]
fn withheld_log_forfeits() {
    let r = native(CASE0);
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    s.set_ghost_as(&a, [12; 32], CASE0, 50).unwrap();
    s.open(6, 100).unwrap();
    assert!(custom(&s.settle(None).unwrap_err(), E_STATE), "no forfeit inside the window");
    s.warp(WINDOW_S + 1);
    let runner = s.runner.insecure_clone();
    assert!(custom(&s.write(op::WRITE_LOG, &rle(0, r.ticks), &runner).unwrap_err(), E_STATE), "the log after the window is refused");
    assert!(custom(&s.submit(&r, r.cps.last().unwrap()).unwrap_err(), E_STATE));
    s.settle(None).unwrap();
    assert_eq!(s.data()[D_STATUS], st::FORFEIT);
    assert_eq!((s.runner_chips(), s.house()), (900, 1100));
}

/// FIN-06 #1 (replaces bond_spam_capped): the runner cannot challenge his own run; two third-party challenges run in
/// parallel (a third is refused while two are open); after one resolves, a third party still proves FORGED on a
/// forged run, and SETTLE pays it the runner's stake (the payout back to the pool; its bond back at CLOSE).
#[test]
fn challenges_open_only_cap_parallel_and_forged_proof() {
    let r = native(CASE0);
    assert!(r.last.players[r.case.human].r.has(rush_core::rules::sf::OUT), "the script's human falls");
    let mut fake = r.last.clone();
    fake.players[r.case.human].r.flags &= !rush_core::rules::sf::OUT;
    fake.players[r.case.human].r.out_tick = 0;
    let fake = bytes(&fake);
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    s.set_ghost_as(&a, [13; 32], CASE0, 50).unwrap();
    s.open(7, 100).unwrap();
    s.submit(&r, &fake).unwrap();
    assert_eq!(s.data()[D_OUT], 0, "the forged World claims survival");
    // the runner's self-challenge (with the genuine cp[0]) is refused
    let runner = s.runner.insecure_clone();
    s.write(op::WRITE_WORLD, &r.cps[0], &runner).unwrap();
    let rb = s.buf(&runner.pubkey());
    assert!(custom(&s.op(op::CHALLENGE, 1, &[], vec![w(rb)], &runner).unwrap_err(), E_STATE), "no self-challenge");
    // two genuine third-party challenges, open at once, verified interleaved
    let (c1, c2, c3) = (s.funded(), s.funded(), s.funded());
    s.challenge(1, &r.cps[0], &c1).unwrap();
    s.challenge(2, &r.cps[1], &c2).unwrap();
    assert_eq!(s.data()[D_OPEN_CHAL], 2);
    let k = (r.cps.len() - 1) as u8;
    assert!(custom(&s.challenge(k, &r.cps[k as usize - 1], &c3).unwrap_err(), E_STATE), "a third while two are open");
    let (p1, p2) = (c1.pubkey(), c2.pubkey());
    for _ in 0..3 {
        s.verify_once(&p1, 6000, &c1).unwrap();
        s.verify_once(&p2, 6000, &c2).unwrap();
    }
    assert!(s.buf_data(&p1)[B_K] == 1 && s.buf_data(&p2)[B_K] == 2, "both still open after interleaved VERIFYs");
    s.verify(&p1, &LADDER, &c1);
    assert_eq!(s.data()[D_OPEN_CHAL], 1);
    assert_eq!(s.data()[D_STATUS], st::SUBMITTED, "segment 1 reproduced");
    // a third party proves the last segment FORGED while c2's challenge is still open (its World is already uploaded)
    let c3k = c3.pubkey();
    let (l3, b3) = (s.lamports(&c3k), s.buf(&c3k));
    s.op(op::CHALLENGE, k as u32, &[], vec![w(b3)], &c3).unwrap();
    s.verify(&c3k, &LADDER, &c3);
    assert_eq!(s.data()[D_STATUS], st::FORGED, "the re-run does not reproduce cp[last]");
    assert_eq!(&s.data()[D_FORGER..D_FORGER + 32], c3k.as_ref());
    assert!(custom(&s.verify_once(&p2, 6000, &c2).unwrap_err(), E_STATE), "a FORGED run stops other re-runs");
    s.set_chips(&c3k, 0);
    s.settle(Some(&c3k)).unwrap();
    assert_eq!(s.data()[D_STATUS], st::FORFEIT);
    assert_eq!((s.runner_chips(), s.house(), s.balance(&c3k)), (900, 1000, 100), "the stake to the forger, the payout back to the pool");
    // bonds back (c3's, and c2's whose challenge the FORGED run left open) on the Solana side
    let duel = s.duel;
    s.op_on(b3, op::CLOSE, 0, &[], vec![ro(duel), w(c3k), w(c3k)], &c3).unwrap();
    assert!(s.lamports(&c3k) + 300_000 >= l3, "bond + rent back to the forger (minus fees)");
    let b2 = s.buf(&p2);
    s.undelegate_ok(b2, vec![ro(duel)], &c2);
    s.op_on(b2, op::CLOSE, 0, &[], vec![ro(duel), w(p2), w(p2)], &c2).unwrap();
    assert_eq!(s.lamports(&b2), 0);
}

/// FIN-06 #4 + (C): a challenger cannot write another's buffer; a buffer in an open challenge is not reclaimable
/// while the duel runs; an unused one is (bond + rent back to its owner); no escrow CLOSE before settle.
#[test]
fn buffers_are_private_and_reclaimable() {
    let r = native(CASE0);
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    s.set_ghost_as(&a, [14; 32], CASE0, 50).unwrap();
    s.open(8, 0).unwrap();
    s.submit(&r, r.cps.last().unwrap()).unwrap();
    let (c1, c2) = (s.funded(), s.funded());
    s.prepare_buf(&c1).unwrap();
    s.write(op::WRITE_WORLD, &r.cps[1], &c1).unwrap();
    let b1 = s.buf(&c1.pubkey());
    let before = s.svm.get_account(&b1).unwrap().data;
    s.prepare_buf(&c2).unwrap();
    let junk = vec![0xAAu8; 900];
    assert!(custom(&s.op(op::WRITE_WORLD, 0, &junk, vec![w(b1)], &c2).unwrap_err(), E_STATE), "c2 cannot write c1's buffer");
    assert_eq!(s.svm.get_account(&b1).unwrap().data, before, "c1's buffer untouched");
    s.op(op::CHALLENGE, 2, &[], vec![w(b1)], &c1).unwrap();
    let (duel, k1, k2) = (s.duel, c1.pubkey(), c2.pubkey());
    assert!(custom(&s.op_on(b1, op::CLOSE, 0, &[], vec![ro(duel), w(k1), w(k1)], &c1).unwrap_err(), E_STATE), "no reclaim during its challenge");
    // c2's unused buffer: reclaimed, bond + rent back
    let (l2, b2) = (s.lamports(&k2), s.buf(&k2));
    let bl = s.lamports(&b2);
    s.op_on(b2, op::CLOSE, 0, &[], vec![ro(duel), w(k2), w(k2)], &c2).unwrap();
    assert!(s.lamports(&b2) == 0 && s.lamports(&k2) + 10_000 >= l2 + bl);
    s.verify(&k1, &LADDER, &c1);
    assert_eq!(s.data()[D_STATUS], st::SUBMITTED);
    let rk = s.runner.pubkey();
    assert!(custom(&s.op(op::CLOSE, 0, &[], vec![w(rk)], &c1).unwrap_err(), E_STATE), "no escrow CLOSE before settle");
}

/// FIN-06 #3 / (D): `delegate_sim` kinds 9 (escrow) and 10 (buffer) read their seeds from the account and get to the
/// delegation program's CPI (absent in LiteSVM); a non-Duel account is refused before it.
#[test]
fn delegate_kinds_9_and_10_reach_the_delegation_cpi() {
    let mut s = S::new();
    let runner = s.runner.insecure_clone();
    let rk = runner.pubkey();
    s.duel = pda(&[b"duel", rk.as_ref(), &1u64.to_le_bytes()]);
    s.op(op::PREPARE, 0, &1u64.to_le_bytes(), vec![ro(SYS)], &runner).unwrap();
    s.prepare_buf(&runner).unwrap();
    let delegate = |s: &mut S, kind: u8, target: Pubkey, who: &Keypair| {
        let mut d = d8("global", "delegate_sim").to_vec();
        d.extend_from_slice(&[kind, 0, 0]);
        let buffer = Pubkey::find_program_address(&[b"buffer", target.as_ref()], &PID).0;
        let rec = Pubkey::find_program_address(&[b"delegation", target.as_ref()], &DELEGATION).0;
        let meta = Pubkey::find_program_address(&[b"delegation-metadata", target.as_ref()], &DELEGATION).0;
        let metas = vec![signer(who.pubkey(), true), ro(s.config), w(buffer), w(rec), w(meta), w(target), ro(PID), ro(DELEGATION), ro(SYS)];
        s.send(d, metas, who)
    };
    let stranger = s.funded();
    let (duel, rb, cfg) = (s.duel, s.buf(&rk), s.config);
    for (kind, target) in [(9u8, duel), (10u8, rb)] {
        // FIN-06 review 2 #1: a foreign payer cannot pick the validator of someone else's escrow / bond buffer.
        // Mutation note: drop the signer check in duel::delegate → this call reaches the CPI → the assert fails.
        assert!(custom(&delegate(&mut s, kind, target, &stranger).unwrap_err(), E_BAD_ARG), "kind {kind}: foreign delegate refused");
        let e = delegate(&mut s, kind, target, &runner).unwrap_err();
        assert!(!custom(&e, E_BAD_ARG) && !custom(&e, E_STATE), "kind {kind} got past the program's checks: {e}");
        println!("delegate_sim kind {kind}: stops at the delegation CPI: {}", e.chars().take(160).collect::<String>());
    }
    let e = delegate(&mut s, 9, cfg, &runner).unwrap_err();
    assert!(custom(&e, E_BAD_ARG), "a non-Duel account refused: {e}");
}

/// FIN-06 review 2 #3: SETTLE of a FORGED run never bricks: a forger with no chips account on the ER gets nothing and
/// its half goes to the pool. Mutation note: drop the fallback (credit()? only) → `settle` errors → this test fails.
#[test]
fn forged_settle_without_forger_chips_pays_the_pool() {
    let r = native(CASE0);
    let mut fake = r.last.clone();
    fake.players[r.case.human].r.flags &= !rush_core::rules::sf::OUT;
    fake.players[r.case.human].r.out_tick = 0;
    let fake = bytes(&fake);
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    s.set_ghost_as(&a, [15; 32], CASE0, 50).unwrap();
    s.open(9, 100).unwrap();
    s.submit(&r, &fake).unwrap();
    let ch = s.funded();
    let k = (r.cps.len() - 1) as u8;
    s.challenge(k, &r.cps[k as usize - 1], &ch).unwrap();
    s.verify(&ch.pubkey(), &LADDER, &ch);
    assert_eq!(s.data()[D_STATUS], st::FORGED);
    let ck = ch.pubkey();
    assert!(s.svm.get_account(&chips_of(&ck)).is_none(), "the forger has no chips account");
    // the forger's chips address is still required (no diverting by passing another account)
    let (ghost, rk, ak) = (s.ghost, s.runner.pubkey(), s.auth.pubkey());
    let p = s.funded();
    assert!(custom(&s.op(op::SETTLE, 0, &[], vec![ro(ghost), w(chips_of(&rk)), w(chips_of(&ak)), w(chips_of(&rk))], &p).unwrap_err(), E_BAD_ARG));
    s.settle(Some(&ck)).unwrap();
    assert_eq!(s.data()[D_STATUS], st::FORFEIT);
    assert_eq!((s.runner_chips(), s.house()), (900, 1100), "stake + payout to the pool");
}

/// Re-review: the forger's real chips account passed read-only is refused (it would have sent the stake to the
/// pool). Mutation note: drop `f.is_writable` → SETTLE succeeds and pays the pool → this test fails.
#[test]
fn forged_settle_refuses_the_forger_chips_read_only() {
    let r = native(CASE0);
    let mut fake = r.last.clone();
    fake.players[r.case.human].r.flags &= !rush_core::rules::sf::OUT;
    fake.players[r.case.human].r.out_tick = 0;
    let fake = bytes(&fake);
    let mut s = S::new();
    let a = s.auth.insecure_clone();
    s.set_ghost_as(&a, [16; 32], CASE0, 50).unwrap();
    s.open(9, 100).unwrap();
    s.submit(&r, &fake).unwrap();
    let ch = s.funded();
    let k = (r.cps.len() - 1) as u8;
    s.challenge(k, &r.cps[k as usize - 1], &ch).unwrap();
    s.verify(&ch.pubkey(), &LADDER, &ch);
    assert_eq!(s.data()[D_STATUS], st::FORGED);
    let ck = ch.pubkey();
    s.set_chips(&ck, 0);
    let (ghost, rk, ak) = (s.ghost, s.runner.pubkey(), s.auth.pubkey());
    let p = s.funded();
    assert!(custom(&s.op(op::SETTLE, 0, &[], vec![ro(ghost), w(chips_of(&rk)), w(chips_of(&ak)), ro(chips_of(&ck))], &p).unwrap_err(), E_BAD_ARG), "read-only forger chips refused");
    assert_eq!(s.data()[D_STATUS], st::FORGED);
    s.settle(Some(&ck)).unwrap();
    assert_eq!((s.house(), s.balance(&ck)), (1000, 100), "writable: the stake to the forger");
}

/// FIN-06 review 2 #4: a PREPARED escrow that was never opened can be undelegated and closed by its runner (and by
/// nobody else). Mutation note: drop the PREPARED clause of `done` → the runner's UNDELEGATE / CLOSE are refused →
/// this test fails.
#[test]
fn never_opened_escrow_closes_by_its_runner() {
    let mut s = S::new();
    let runner = s.runner.insecure_clone();
    let rk = runner.pubkey();
    s.duel = pda(&[b"duel", rk.as_ref(), &5u64.to_le_bytes()]);
    s.op(op::PREPARE, 0, &5u64.to_le_bytes(), vec![ro(SYS)], &runner).unwrap();
    let m = s.funded();
    let duel = s.duel;
    assert!(custom(&s.op(op::UNDELEGATE, 0, &[], vec![w(MAGIC_CONTEXT), ro(MAGIC_PROGRAM)], &m).unwrap_err(), E_STATE), "not by a stranger");
    assert!(custom(&s.op(op::CLOSE, 0, &[], vec![w(rk)], &m).unwrap_err(), E_STATE), "not by a stranger");
    s.undelegate_ok(duel, vec![], &runner);
    let (dl, l0) = (s.lamports(&duel), s.lamports(&rk));
    s.op(op::CLOSE, 0, &[], vec![w(rk)], &runner).unwrap();
    assert!(s.lamports(&duel) == 0 && s.lamports(&rk) + 10_000 >= l0 + dl, "rent back to the runner");
}
