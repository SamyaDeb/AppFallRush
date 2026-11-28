//! Phase E (FIN-03 D-A, FIN-04, FIN-06): Ghost Duels. Compiled only with `--features arena` (which enables rush-core
//! `duel`).
//!
//! A human races the champion's recorded Final. The run is optimistic: the runner posts the input log (on chain) and
//! one checkpoint every [`SEG`] ticks; anyone but the runner can challenge a segment, and the program re-runs it from
//! the challenger's World with rush-core `step_slice`.
//!
//! **Where each step runs** (chips are ER accounts: `["chips", wallet]` is delegated, kind 6):
//! - Solana (base): GHOST (the authority's GhostSet, read-only on the ER), PREPARE (the DuelEscrow) and BUF_PREPARE
//!   (a World buffer, the bond deposited in it), each then delegated with `delegate_sim` (kinds 9, 10); after
//!   UNDELEGATE, CLOSE returns the lamports.
//! - ER (ER clock): OPEN, WRITE_LOG, WRITE_WORLD, SUBMIT, CHALLENGE, VERIFY, SETTLE, UNDELEGATE (commit +
//!   undelegate through the Magic program).
//!
//! **Rules**:
//! - GhostSet (game authority, PDA `["ghost", final_transcript]`, one per champion Final): seed, Final seats,
//!   champion slot, map_hash, the ghost's result (ticks after RUSH). Attested, not proven. OPEN reads all of it from
//!   it, never from the opener, and checks the maps against map_hash.
//! - cp[0] is built here (`director::start_final`, every seat non-BOT, `pf::DUEL` on the human); checkpoints are
//!   `sha256(World::to_bytes)`; the result is read from the last World (sha256 = cp[last]).
//! - Money (chips): OPEN debits the stake and locks an equal payout from the house Duel pool, which is the own
//!   ChipBalance of the game authority that wrote the GhostSet (refused when it cannot cover it). SETTLE: WON → stake + payout to the runner; LOST / FORFEIT → both to the pool; FORGED → the
//!   stake to the challenger who proved it, the payout back to the pool.
//! - The log, the last World and SUBMIT must land within [`WINDOW_S`] of OPEN, else SETTLE forfeits.
//! - Challenges: not by the runner; each in its own buffer `["dbuf", duel, challenger]` (one challenge per buffer,
//!   state in the buffer, so challenges run in parallel); at most [`MAX_OPEN`] open at a time; within the challenge
//!   window (SUBMIT + [`WINDOW_S`], pushed to at least now + [`EXTEND_S`] whenever a VERIFY completes). The bond
//!   ([`BOND`] lamports, deposited at BUF_PREPARE) goes to the runner when the segment reproduces, back otherwise.
//!
//! One Anchor instruction, `duel_op(op, a, data)` with `[signer, target]` + per-op remaining accounts (program size).

use anchor_lang::prelude::*;
use anchor_lang::solana_program::program::invoke;
use anchor_lang::solana_program::system_instruction;
use ephemeral_rollups_sdk::cpi::DelegateConfig;
use rush_core::config::MovementParams;
use rush_core::input::InputCmd;
use rush_core::mapblob::MapView;
use rush_core::world::{pf, StepEvents, World, MAX_PLAYERS};

use crate::gate::ArenaError;
use crate::sim::{self, map_bytes, ProgHasher};

pub const DUEL_SEED: &[u8] = b"duel";
pub const GHOST_SEED: &[u8] = b"ghost";
pub const BUF_SEED: &[u8] = b"dbuf";
/// Ticks per checkpoint segment.
pub const SEG: u32 = 300;
/// Checkpoints cp[0..MAX_CP] (the Final's intro + 120 s RUSH at 30 Hz is 3,751 ticks: 14 with cp[0]; 2 spare).
pub const MAX_CP: usize = 16;
/// Input log capacity (1,024 runs of 6 bytes).
pub const LOG_MAX: usize = 6144;
pub const RUN_BYTES: usize = 6;
/// The Duel roster hash (`start_final`'s transcript input; every Duel uses the same).
pub const ROSTER_DOMAIN: &[u8] = b"fallrush-duel-roster-v1";
/// The duel and challenge windows (s).
pub const WINDOW_S: i64 = 600;
/// A completed VERIFY keeps the challenge window open at least this long (s).
pub const EXTEND_S: i64 = 60;
/// Challenge bond: 0.01 SOL.
pub const BOND: u64 = 10_000_000;
/// Open challenges at a time.
pub const MAX_OPEN: u8 = 2;
/// World buffer: `"FRDUELBF" | duel 32 | owner 32 | len u32 @72 | k @76 | part @77 | used @78 | _ | seg_done u32 @80 |
/// cur_run u32 @84 | cur_off u32 @88 | _ 4 | bond_to 32 @96 | World bytes @128`.
pub const BUF_MAGIC: &[u8; 8] = b"FRDUELBF";
pub const BUF_HDR: usize = 128;
pub const BUF_SPACE: usize = BUF_HDR + sim::WORLD_BYTES;

pub mod status {
    /// Prepared on Solana (PREPARE): OPEN on the ER fills it.
    pub const PREPARED: u8 = 0;
    pub const OPEN: u8 = 1;
    pub const SUBMITTED: u8 = 2;
    /// A challenged segment did not reproduce its checkpoint: the run is void (SETTLE pays the challenger).
    pub const FORGED: u8 = 3;
    pub const WON: u8 = 4;
    pub const LOST: u8 = 5;
    /// No run in the window, or a FORGED run settled.
    pub const FORFEIT: u8 = 6;
}

/// `duel_op` codes: the target account, then the remaining accounts.
pub mod op {
    /// ER. target duel. Runner, OPEN: log bytes at offset `a`.
    pub const WRITE_LOG: u8 = 0;
    /// ER. target duel; [buffer]. The buffer's owner: World bytes at offset `a` (the runner while OPEN, others while
    /// SUBMITTED; never during the buffer's own challenge).
    pub const WRITE_WORLD: u8 = 1;
    /// ER. target duel; [the runner's buffer]. `a` = ticks, data = cp[1..].
    pub const SUBMIT: u8 = 2;
    /// ER. target duel; [the challenger's buffer]. Segment `a`.
    pub const CHALLENGE: u8 = 3;
    /// ER. target duel; [lobby map, Final map, the challenger's buffer]. Anyone: `a` = work budget.
    pub const VERIFY: u8 = 4;
    /// ER. target duel; [GhostSet, the runner's chips, the house chips, (FORGED: the forger's chips)]. Anyone.
    pub const SETTLE: u8 = 5;
    /// Solana. target GhostSet; [GameConfig, system]. Authority: data = final_transcript | map_hash | seed |
    /// ghost_ticks u32 | slots[3] | champ (the GhostSet layout after `authority`; the seats are the authority's word).
    pub const GHOST: u8 = 6;
    /// ER. target duel; [GhostSet, the runner's chips, the house chips, lobby map, Final map]. Runner: data = stake.
    pub const OPEN: u8 = 7;
    /// Solana. target duel (PDA of the signer and `data` = id u64); [system].
    pub const PREPARE: u8 = 8;
    /// Solana. target duel (any key); [buffer, system]. The signer's buffer, `BOND` lamports deposited.
    pub const BUF_PREPARE: u8 = 9;
    /// ER. Anyone: commit + undelegate the target: the duel once settled [magic context, magic program], or a
    /// buffer with no open challenge (or of a duel that is over) [magic context, magic program, its duel].
    pub const UNDELEGATE: u8 = 12;
    /// Solana. target = the duel, settled [runner]: its lamports to the runner. target = a buffer [its duel, owner,
    /// bond_to] with no open challenge (or the duel over / gone): the bond to `bond_to`, the rest to the owner.
    pub const CLOSE: u8 = 13;
}

/// The champion's ghost (authority-attested, not proven): one per champion Final.
#[account(zero_copy)]
#[repr(C)]
pub struct GhostSet {
    pub authority: Pubkey,
    pub final_transcript: [u8; 32],
    /// sha256(sha256(lobby blob) ‖ sha256(Final map blob)).
    pub map_hash: [u8; 32],
    pub seed: [u8; 32],
    /// The ghost's result: ticks after RUSH (the champion's fall, or the Final's end when it won).
    pub ghost_ticks: u32,
    pub slots: [u8; 3],
    pub champ: u8,
    pub bump: u8,
    pub _pad: [u8; 7],
}

#[account(zero_copy)]
#[repr(C)]
pub struct DuelEscrow {
    pub runner: Pubkey,
    pub seed: [u8; 32],
    pub lobby_map: Pubkey,
    pub final_map: Pubkey,
    /// The challenger who proved FORGED.
    pub forger: Pubkey,
    pub ghost_set: Pubkey,
    pub cps: [[u8; 32]; MAX_CP],
    pub log: [u8; LOG_MAX],
    pub id: u64,
    pub stake: u64,
    /// The payout locked from the pool at OPEN.
    pub locked: u64,
    /// Unix time (ER clock): the submit deadline, then the challenge deadline.
    pub window_end: i64,
    pub chal_end: i64,
    pub ghost_tick: u32,
    /// World tick of cp[0].
    pub t0: u32,
    pub ticks: u32,
    pub out_tick: u32,
    pub log_len: u32,
    /// RUSH and timer ticks of the last World (the result is measured from RUSH).
    pub rush_tick: u32,
    pub rush_end: u32,
    /// Challenges re-run to the end.
    pub verified: u32,
    pub status: u8,
    pub n_cp: u8,
    pub human: u8,
    /// 1 = the human was out (at `out_tick`), 0 = survived to the timer.
    pub out: u8,
    pub bump: u8,
    /// Challenges open now.
    pub open_chal: u8,
    pub slots: [u8; 3],
    pub _pad: [u8; 7],
}

pub const DUEL_SPACE: usize = 8 + core::mem::size_of::<DuelEscrow>();
pub const GHOST_SPACE: usize = 8 + core::mem::size_of::<GhostSet>();
const _: () = assert!(DUEL_SPACE <= 10_240);

/// `require!` without Anchor's per-site source location (program size).
#[inline(never)]
fn ensure(c: bool, e: ArenaError) -> Result<()> {
    if c {
        Ok(())
    } else {
        Err(bad(e))
    }
}

#[inline(never)]
fn bad(e: ArenaError) -> Error {
    Error::from(e)
}

/// Remaining account `i`.
#[inline(never)]
fn nth<'a, 'b>(rem: &'a [AccountInfo<'b>], i: usize) -> Result<&'a AccountInfo<'b>> {
    rem.get(i).ok_or_else(|| bad(ArenaError::DuelBadArg))
}

fn sha(b: &[u8]) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[b]).to_bytes()
}

fn now() -> Result<i64> {
    Ok(Clock::get()?.unix_timestamp)
}

fn pda(seeds: &[&[u8]]) -> (Pubkey, u8) {
    Pubkey::find_program_address(seeds, &crate::ID)
}

fn u32at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

fn put32(d: &mut [u8], o: usize, v: u32) {
    d[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// sha256(sha256(lobby blob) ‖ sha256(Final blob)) (the GhostSet's map_hash).
pub fn duel_map_hash(lobby: &[u8], fin: &[u8]) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[&sha(lobby), &sha(fin)]).to_bytes()
}

/// The Duel World at cp[0] (the same construction as the native harness, `tests/duel.rs`).
pub fn duel_world(w: &mut World, lobby: &MapView, seed: &[u8; 32], slots: &[u8; 3], human: u8) {
    let mut h = ProgHasher;
    let rh = sha(ROSTER_DOMAIN);
    let alive = (1u16 << slots[0]) | (1u16 << slots[1]) | (1u16 << slots[2]);
    w.reset(lobby, rush_core::config_data::MOVEMENT_V4.tick_rate_hz as u32);
    rush_core::rules::director::start_final(w, lobby, seed, MAX_PLAYERS as u8, &rh, alive, &[0; MAX_PLAYERS], &mut h);
    let mut s = 0;
    while s < MAX_PLAYERS {
        w.players[s].flags &= !pf::BOT;
        s += 1;
    }
    w.players[human as usize].flags |= pf::DUEL;
}

/// The blob body of a sealed map account of this program, and its view.
fn view<'a>(info: &AccountInfo, d: &'a [u8]) -> Result<(&'a [u8], MapView<'a>)> {
    let b = map_bytes(info, d).ok_or_else(|| bad(ArenaError::DuelBadMap))?;
    Ok((b, MapView::new(b).map_err(|_| bad(ArenaError::DuelBadMap))?))
}

/// A new program PDA of `space` bytes (raw create), its first 8 bytes `disc`.
#[inline(never)]
/// `seeds` without the bump (at most 3); returns the bump. `head` is written after the 8 bytes `disc`.
fn create<'a>(payer: &AccountInfo<'a>, acc: &AccountInfo<'a>, sys: &AccountInfo<'a>, seeds: &[&[u8]], space: usize, disc: &[u8], head: &[&[u8]]) -> Result<u8> {
    let (k, bump) = pda(seeds);
    ensure(acc.key() == k && acc.owner != &crate::ID, ArenaError::DuelBadArg)?;
    let b = [bump];
    let mut sb: [&[u8]; 4] = [&[]; 4];
    sb[..seeds.len()].copy_from_slice(seeds);
    sb[seeds.len()] = &b;
    crate::econ::create_pda(payer, acc, sys, &sb[..seeds.len() + 1], space as u64, &crate::ID)?;
    let mut d = acc.try_borrow_mut_data()?;
    d[..8].copy_from_slice(disc);
    let mut o = 8;
    for h in head {
        d[o..o + h.len()].copy_from_slice(h);
        o += h.len();
    }
    Ok(bump)
}

/// Moves `v` lamports between two program-writable accounts.
#[inline(never)]
fn pay(from: &AccountInfo, to: &AccountInfo, v: u64) -> Result<()> {
    **from.try_borrow_mut_lamports()? -= v;
    **to.try_borrow_mut_lamports()? += v;
    Ok(())
}

/// Closes a program account: every lamport to `to` (the runtime drops the empty account at the end of the tx).
fn close(acc: &AccountInfo, to: &AccountInfo) -> Result<()> {
    acc.try_borrow_mut_data()?[..8].fill(0);
    pay(acc, to, acc.lamports())
}

/// The World buffer of `duel` (checked: this program's, header, PDA of its owner).
fn buffer<'a, 'b>(info: &'a AccountInfo<'b>, duel: &Pubkey) -> Result<core::cell::RefMut<'a, &'b mut [u8]>> {
    let d = info.try_borrow_mut_data()?;
    ensure(info.owner == &crate::ID && d.len() >= BUF_SPACE && &d[..8] == BUF_MAGIC && d[8..40] == duel.to_bytes(), ArenaError::DuelBadArg)?;
    ensure(info.key() == pda(&[BUF_SEED, duel.as_ref(), &d[40..72]]).0, ArenaError::DuelBadArg)?;
    Ok(d)
}

fn buf_world(d: &[u8]) -> &[u8] {
    let n = (u32at(d, 72) as usize).min(sim::WORLD_BYTES);
    &d[BUF_HDR..BUF_HDR + n]
}

/// A `["chips", wallet]` ChipBalance (checked; on the ER a delegated balance reads as this program's).
fn chips<'a>(info: &'a AccountInfo, wallet: &Pubkey) -> Result<core::cell::RefMut<'a, crate::econ::ChipBalance>> {
    ensure(info.key() == pda(&[crate::econ::CHIPS_SEED, wallet.as_ref()]).0, ArenaError::DuelBadArg)?;
    sim::zero_copy_mut::<crate::econ::ChipBalance>(info).ok_or_else(|| bad(ArenaError::DuelBadArg))
}

fn credit(info: &AccountInfo, wallet: &Pubkey, v: u64) -> Result<()> {
    let mut c = chips(info, wallet)?;
    c.balance = c.balance.saturating_add(v);
    Ok(())
}

/// The game authority (GameConfig: disc 8 | version 1 | bump 1 | admin 32 | game_authority 32).
fn authority(config: &AccountInfo, signer: &Pubkey) -> Result<()> {
    let c = config.try_borrow_data()?;
    ensure(config.key() == pda(&[crate::state::CONFIG_SEED]).0 && config.owner == &crate::ID && c.len() >= 74 && c[42..74] == signer.to_bytes(), ArenaError::DuelBadArg)
}

/// The escrow may leave the ER / close: settled, or PREPARED and never opened (its runner only).
fn done(d: &DuelEscrow, me: &Pubkey) -> bool {
    d.status >= status::WON || (d.status == status::PREPARED && *me == d.runner)
}

/// The duel is over (or gone): no re-run can still need a buffer.
fn over(e: &AccountInfo) -> bool {
    sim::zero_copy_ref::<DuelEscrow>(e).map(|d| d.status != status::SUBMITTED).unwrap_or(true)
}

fn escrow<'a>(info: &'a AccountInfo) -> Result<core::cell::RefMut<'a, DuelEscrow>> {
    sim::zero_copy_mut::<DuelEscrow>(info).ok_or_else(|| bad(ArenaError::DuelState))
}

/// `delegate_sim` kinds 9 (DuelEscrow) and 10 (World buffer), any payer.
pub fn delegate(ctx: &Context<crate::DelegateSim>, kind: u8, validator: Option<Pubkey>) -> Result<()> {
    // the seeds come from the account's own data; the delegation program checks they derive it
    let info = ctx.accounts.pda.to_account_info();
    let (a, b): ([u8; 32], [u8; 32]) = {
        let d = info.try_borrow_data()?;
        ensure(d.len() >= BUF_SPACE && (kind == 9 || kind == 10), ArenaError::DuelBadArg)?;
        let off = if kind == 9 { 8 + core::mem::offset_of!(DuelEscrow, id) } else { 40 };
        // only the escrow's runner (kind 9) or the buffer's owner (kind 10) picks its validator
        ensure(d[if kind == 9 { 8 } else { 40 }..][..32] == ctx.accounts.authority.key().to_bytes(), ArenaError::DuelBadArg)?;
        (d[8..40].try_into().unwrap(), d[off..off + 32].try_into().unwrap())
    };
    let cfg = DelegateConfig { validator, ..Default::default() };
    ctx.accounts.delegate_pda(&ctx.accounts.authority, &[if kind == 9 { DUEL_SEED } else { BUF_SEED }, &a, &b[..if kind == 9 { 8 } else { 32 }]], cfg)?;
    Ok(())
}

/// Every Duel step (see [`op`]).
pub fn duel_op<'info>(ctx: Context<'info, crate::DuelOp<'info>>, op: u8, a: u32, data: Vec<u8>) -> Result<()> {
    let signer = ctx.accounts.signer.to_account_info();
    let me = signer.key();
    let di = ctx.accounts.duel.to_account_info();
    let dk = di.key();
    let rem = ctx.remaining_accounts;
    let acc = |i: usize| nth(rem, i);
    let u64d = || -> Result<u64> { Ok(u64::from_le_bytes(data.get(..8).ok_or_else(|| bad(ArenaError::DuelBadArg))?.try_into().unwrap())) };
    match op {
        op::GHOST => ghost(&signer, &di, acc(0)?, acc(1)?, &data),
        op::PREPARE => {
            ensure(data.len() == 8, ArenaError::DuelBadArg)?;
            let bump = create(&signer, &di, acc(0)?, &[DUEL_SEED, me.as_ref(), &data], DUEL_SPACE, DuelEscrow::DISCRIMINATOR, &[me.as_ref()])?;
            let mut d = escrow(&di)?;
            d.id = u64::from_le_bytes(data[..8].try_into().unwrap());
            d.bump = bump;
            Ok(())
        }
        op::BUF_PREPARE => {
            let b = acc(0)?;
            create(&signer, b, acc(1)?, &[BUF_SEED, dk.as_ref(), me.as_ref()], BUF_SPACE, BUF_MAGIC, &[dk.as_ref(), me.as_ref(), &[0; 24], me.as_ref()])?;
            invoke(&system_instruction::transfer(&me, b.key, BOND), &[signer.clone(), b.clone(), acc(1)?.clone()])?;
            Ok(())
        }
        op::OPEN => open(&me, &di, rem, u64d()?),
        op::WRITE_LOG | op::WRITE_WORLD => {
            // the log (escrow bytes, runner, OPEN) or the signer's own buffer World (runner OPEN / others SUBMITTED;
            // never during the buffer's own challenge)
            let t = now()?;
            let (st, runner, we, ce) = {
                let d = escrow(&di)?;
                (d.status, d.runner, d.window_end, d.chal_end)
            };
            let open = st == status::OPEN && me == runner && t <= we;
            let (x, base, cap, len_at) = if op == op::WRITE_LOG {
                ensure(open, ArenaError::DuelState)?;
                (&di, 8 + core::mem::offset_of!(DuelEscrow, log), LOG_MAX, 8 + core::mem::offset_of!(DuelEscrow, log_len))
            } else {
                let b = acc(0)?;
                let bd = buffer(b, &dk)?;
                ensure((open || (st == status::SUBMITTED && t <= ce)) && bd[40..72] == me.to_bytes() && bd[76] == 0, ArenaError::DuelState)?;
                (b, BUF_HDR, sim::WORLD_BYTES, 72)
            };
            let mut bd = x.try_borrow_mut_data()?;
            let o = a as usize;
            ensure(o + data.len() <= cap, ArenaError::DuelBadArg)?;
            let len = if o == 0 && op == op::WRITE_WORLD { 0 } else { u32at(&bd, len_at) };
            bd[base + o..base + o + data.len()].copy_from_slice(&data);
            put32(&mut bd, len_at, len.max((o + data.len()) as u32));
            Ok(())
        }
        op::SUBMIT => {
            let bd = buffer(acc(0)?, &dk)?;
            ensure(bd[40..72] == me.to_bytes(), ArenaError::DuelBadArg)?;
            submit(&mut *escrow(&di)?, me, a, &data, buf_world(&bd))
        }
        op::CHALLENGE => challenge(&mut *escrow(&di)?, me, a, &mut buffer(acc(0)?, &dk)?),
        op::VERIFY => verify(&mut *escrow(&di)?, acc(0)?, acc(1)?, &mut buffer(acc(2)?, &dk)?, a),
        op::SETTLE => settle(&mut *escrow(&di)?, rem),
        op::UNDELEGATE => {
            // the escrow once settled (or never opened, by its runner), or (with the escrow as remaining 2) a
            // buffer with no open challenge
            let ok = match rem.get(2) {
                Some(e) => buffer(&di, &e.key())?[76] == 0 || over(e),
                None => done(&*escrow(&di)?, &me),
            };
            ensure(ok, ArenaError::DuelState)?;
            crate::magic::commit(&signer, acc(0)?, acc(1)?, core::slice::from_ref(&di), true)
        }
        op::CLOSE => {
            // the escrow (settled) → the runner [runner]; a buffer → the bond to bond_to, the rest to its owner
            // [duel, owner, bond_to] (no open challenge in it, unless the duel is over or gone)
            let (x, y) = (acc(0)?, rem.get(1));
            if let Some(owner) = y {
                let bond_to = acc(2)?;
                {
                    let bd = buffer(&di, &x.key())?;
                    let over = over(x);
                    ensure((bd[76] == 0 || over) && bd[40..72] == owner.key().to_bytes() && bd[96..128] == bond_to.key().to_bytes(), ArenaError::DuelState)?;
                }
                pay(&di, bond_to, BOND)?;
                close(&di, owner)
            } else {
                {
                    let d = escrow(&di)?;
                    ensure(done(&d, &me) && x.key() == d.runner, ArenaError::DuelState)?;
                }
                close(&di, x)
            }
        }
        _ => Err(bad(ArenaError::DuelBadArg)),
    }
}

/// GHOST: the game authority writes the champion's GhostSet (once per final_transcript). `data` is the GhostSet's
/// bytes after `authority`: final_transcript | map_hash | seed | ghost_ticks u32 | slots[3] | champ.
fn ghost<'a>(signer: &AccountInfo<'a>, g: &AccountInfo<'a>, config: &AccountInfo<'a>, sys: &AccountInfo<'a>, data: &[u8]) -> Result<()> {
    ensure(data.len() == 104 && data[100..103].iter().all(|&x| x < MAX_PLAYERS as u8) && data[100..103].contains(&data[103]), ArenaError::DuelBadArg)?;
    authority(config, &signer.key())?;
    create(signer, g, sys, &[GHOST_SEED, &data[..32]], GHOST_SPACE, GhostSet::DISCRIMINATOR, &[signer.key.as_ref(), data])?;
    Ok(())
}

/// OPEN(stake) on a PREPARED escrow against a GhostSet: stake debited, the payout locked from the pool, cp[0] built,
/// the duel window starts.
fn open(runner: &Pubkey, di: &AccountInfo, rem: &[AccountInfo], stake: u64) -> Result<()> {
    ensure(rem.len() >= 5, ArenaError::DuelBadArg)?;
    let (gi, ci, hp, lobby, fin) = (&rem[0], &rem[1], &rem[2], &rem[3], &rem[4]);
    let g = *sim::zero_copy_ref::<GhostSet>(gi).ok_or_else(|| bad(ArenaError::DuelBadArg))?;
    let mut w = sim::heap_world();
    {
        let ld = lobby.try_borrow_data()?;
        let fd = fin.try_borrow_data()?;
        let (lb, lv) = view(lobby, &ld)?;
        let (fb, _) = view(fin, &fd)?;
        ensure(duel_map_hash(lb, fb) == g.map_hash, ArenaError::DuelBadMap)?;
        duel_world(&mut w, &lv, &g.seed, &g.slots, g.champ);
        // the Final map is the deal's 4th map (deal id byte of the header)
        ensure(fd[45] == w.dir.deal.maps[3], ArenaError::DuelBadMap)?;
    }
    let mut d = escrow(di)?;
    ensure(d.status == status::PREPARED && d.runner == *runner, ArenaError::DuelState)?;
    if stake > 0 {
        // the payout is locked now, so SETTLE can always pay it
        // the house Duel pool = the chips of the game authority that wrote the GhostSet
        crate::econ::debit(&mut *chips(hp, &g.authority)?, stake)?;
        crate::econ::debit(&mut *chips(ci, runner)?, stake)?;
    }
    d.seed = g.seed;
    d.lobby_map = lobby.key();
    d.final_map = fin.key();
    let mut b = [0u8; sim::WORLD_BYTES];
    let n = w.to_bytes(&mut b);
    d.cps[0] = sha(&b[..n]);
    d.ghost_tick = g.ghost_ticks;
    d.t0 = w.tick;
    d.status = status::OPEN;
    d.human = g.champ;
    d.slots = g.slots;
    d.stake = stake;
    d.locked = stake;
    d.window_end = now()? + WINDOW_S;
    d.ghost_set = gi.key();
    Ok(())
}

/// SUBMIT: the log is on chain, the last World (the runner's buffer) hashes to cp[last] and is a finished Duel
/// Final; the result is read from it.
fn submit(d: &mut DuelEscrow, me: Pubkey, ticks: u32, cps: &[u8], last: &[u8]) -> Result<()> {
    let t = now()?;
    ensure(d.status == status::OPEN && me == d.runner && t <= d.window_end, ArenaError::DuelState)?;
    let n_cp = ticks.div_ceil(SEG) as usize + 1;
    ensure(ticks > 0 && cps.len() == 32 * (n_cp - 1) && n_cp <= MAX_CP, ArenaError::DuelBadRun)?;
    // a log shorter than the run is caught by any challenge of a segment it does not cover (VERIFY: FORGED)
    ensure(d.log_len as usize >= RUN_BYTES, ArenaError::DuelBadLog)?;
    ensure(sha(last)[..] == cps[cps.len() - 32..], ArenaError::DuelBadCheckpoint)?;
    let mut w = sim::heap_world();
    let h = d.human as usize;
    ensure(w.load_from(last) && w.tick == d.t0.wrapping_add(ticks) && w.dir.round == 4 && w.round.has_result && rush_core::rules::timed::duel_slot(&w) == Some(h), ArenaError::DuelBadRun)?;
    let r = w.players[h].r;
    d.out = r.has(rush_core::rules::sf::OUT) as u8;
    d.out_tick = r.out_tick;
    d.rush_tick = w.round.rush_tick;
    d.rush_end = w.round.rush_end;
    let mut k = 1;
    while k < n_cp {
        d.cps[k].copy_from_slice(&cps[32 * (k - 1)..32 * k]);
        k += 1;
    }
    d.n_cp = n_cp as u8;
    d.ticks = ticks;
    d.chal_end = t + WINDOW_S;
    d.status = status::SUBMITTED;
    Ok(())
}

/// CHALLENGE k by the buffer's owner (never the runner): its World must be cp[k-1]; the re-run state lives in it.
fn challenge(d: &mut DuelEscrow, me: Pubkey, k: u32, bd: &mut [u8]) -> Result<()> {
    ensure(d.status == status::SUBMITTED && d.open_chal < MAX_OPEN && now()? <= d.chal_end && me != d.runner, ArenaError::DuelState)?;
    ensure(bd[40..72] == me.to_bytes() && bd[76] == 0 && bd[78] == 0, ArenaError::DuelState)?;
    ensure(k >= 1 && k < d.n_cp as u32, ArenaError::DuelBadArg)?;
    let world = buf_world(bd);
    ensure(!world.is_empty() && sha(world) == d.cps[k as usize - 1], ArenaError::DuelBadCheckpoint)?;
    // log cursor at tick (k-1) * SEG after cp[0]
    let skip = (k - 1) * SEG;
    let (mut i, mut t) = (0usize, 0u32);
    // a log that ends before the segment leaves the cursor at its end: VERIFY then proves FORGED
    while i + RUN_BYTES <= d.log_len as usize {
        let len = u16::from_le_bytes([d.log[i], d.log[i + 1]]) as u32;
        if t + len > skip {
            break;
        }
        t += len;
        i += RUN_BYTES;
    }
    let t = t.min(skip);
    bd[76] = k as u8;
    bd[77] = 0;
    put32(bd, 80, 0);
    put32(bd, 84, (i / RUN_BYTES) as u32);
    put32(bd, 88, skip - t);
    d.open_chal += 1;
    Ok(())
}

/// VERIFY: steps the buffer's open challenge until `budget` work units are spent or the segment ends, the World kept
/// in the buffer; at the end compares it with cp[k] (not reproduced → FORGED, the challenger recorded).
fn verify(d: &mut DuelEscrow, lobby: &AccountInfo, fin: &AccountInfo, bd: &mut [u8], budget: u32) -> Result<()> {
    let budget = budget.clamp(1, sim::CRANK_MAX_WORK);
    let k = bd[76] as u32;
    ensure(d.status == status::SUBMITTED && k != 0, ArenaError::DuelState)?;
    ensure(lobby.key() == d.lobby_map && fin.key() == d.final_map, ArenaError::DuelBadMap)?;
    let seg_len = SEG.min(d.ticks - (k - 1) * SEG);
    let (mut part, mut done, mut run, mut off) = (bd[77], u32at(bd, 80), u32at(bd, 84), u32at(bd, 88));
    let mut w = sim::heap_world();
    ensure(w.load_from(buf_world(bd)), ArenaError::DuelBadCheckpoint)?;
    let mut h = ProgHasher;
    let fd = fin.try_borrow_data()?;
    let (_, fv) = view(fin, &fd)?;
    if part == 0 && rush_core::rules::director::needs_map(&w).is_some() {
        rush_core::rules::director::load_round(&mut w, &fv, &mut h);
    }
    // cp[0] is at ROUND_INTRO before the Final map loads: every tick after it runs on the Final map
    ensure(w.round_index >= 1 && w.map_key < 4, ArenaError::DuelBadMap)?;
    let mut sc = sim::heap_scene(fv);
    let mut ev: Box<StepEvents> = Box::default();
    let params = MovementParams::default();
    let mut left = budget;
    let mut short = false;
    while done < seg_len && left > 0 {
        let mut inputs = [None; MAX_PLAYERS];
        let i = run as usize * RUN_BYTES;
        if i + RUN_BYTES > d.log_len as usize {
            // the log ends inside the run: the submitted run cannot be what it claims
            short = true;
            break;
        }
        inputs[d.human as usize] = Some(InputCmd { move_x: d.log[i + 2] as i8, move_y: d.log[i + 3] as i8, buttons: d.log[i + 4], cam_yaw: (d.log[i + 5] as u16) << 8 });
        ev.n = 0;
        part = rush_core::world::step_slice(&mut w, &inputs, &fv, &params, &mut h, &mut ev, &mut sc, part, left);
        left = left.saturating_sub(sc.work.get().max(1));
        if part == 0 {
            done += 1;
            off += 1;
            if off >= u16::from_le_bytes([d.log[i], d.log[i + 1]]) as u32 {
                off = 0;
                run += 1;
            }
        }
    }
    drop(sc);
    let n = w.to_bytes(&mut bd[BUF_HDR..]);
    put32(bd, 72, n as u32);
    bd[77] = part;
    put32(bd, 80, done);
    put32(bd, 84, run);
    put32(bd, 88, off);
    if done < seg_len && !short {
        return Ok(());
    }
    let ok = !short && sha(&bd[BUF_HDR..BUF_HDR + n]) == d.cps[k as usize];
    bd[76] = 0;
    bd[78] = 1;
    d.open_chal -= 1;
    d.verified += 1;
    d.chal_end = d.chal_end.max(now()? + EXTEND_S);
    let owner: [u8; 32] = bd[40..72].try_into().unwrap();
    if ok {
        bd[96..128].copy_from_slice(d.runner.as_ref());
    } else {
        d.status = status::FORGED;
        d.forger = Pubkey::new_from_array(owner);
    }
    Ok(())
}

/// SETTLE: OPEN past the duel window → FORFEIT (stake + payout to the pool); FORGED → FORFEIT (the stake to the
/// forger, the payout back to the pool); SUBMITTED with no open challenge past the challenge window → WON (stake +
/// payout to the runner) when the human's time after RUSH beats the ghost's, else LOST (both to the pool).
fn settle(d: &mut DuelEscrow, rem: &[AccountInfo]) -> Result<()> {
    ensure(rem.len() >= 3 && rem[0].key() == d.ghost_set, ArenaError::DuelBadArg)?;
    let (gi, ci, hp) = (&rem[0], &rem[1], &rem[2]);
    let g = *sim::zero_copy_ref::<GhostSet>(gi).ok_or_else(|| bad(ArenaError::DuelBadArg))?;
    let pool_add = |v: u64| credit(hp, &g.authority, v);
    let t = now()?;
    let (stake, locked) = (d.stake, d.locked);
    let next = match d.status {
        status::OPEN if t > d.window_end => {
            pool_add(stake + locked)?;
            status::FORFEIT
        }
        status::FORGED => {
            // the stake to the forger (its chips PDA, writable); a forger with no chips account on the ER (not this
            // program's) gets nothing and the stake goes to the pool, so SETTLE never bricks
            let f = nth(rem, 3)?;
            ensure(f.key() == pda(&[crate::econ::CHIPS_SEED, d.forger.as_ref()]).0 && f.is_writable, ArenaError::DuelBadArg)?;
            // writable checked above, so credit fails only when f is not this program's ChipBalance (none on the ER)
            let paid = credit(f, &d.forger, stake).is_ok();
            pool_add(locked + if paid { 0 } else { stake })?;
            status::FORFEIT
        }
        status::SUBMITTED if d.open_chal == 0 && t > d.chal_end => {
            let human = if d.out == 1 { d.out_tick.saturating_sub(d.rush_tick) } else { d.rush_end.saturating_sub(d.rush_tick) };
            if human > g.ghost_ticks {
                credit(ci, &d.runner, stake + locked)?;
                status::WON
            } else {
                pool_add(stake + locked)?;
                status::LOST
            }
        }
        _ => return Err(bad(ArenaError::DuelState)),
    };
    d.status = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout `crates/rush-core-sbf-check/tests/duel.rs` reads.
    #[test]
    fn layout() {
        use core::mem::offset_of;
        assert_eq!(offset_of!(DuelEscrow, forger), 128);
        assert_eq!(offset_of!(DuelEscrow, cps), 192);
        assert_eq!(offset_of!(DuelEscrow, id), 6848);
        assert_eq!(offset_of!(DuelEscrow, stake), 6856);
        assert_eq!(offset_of!(DuelEscrow, chal_end), 6880);
        assert_eq!(offset_of!(DuelEscrow, t0), 6892);
        assert_eq!(offset_of!(DuelEscrow, out_tick), 6900);
        assert_eq!(offset_of!(DuelEscrow, verified), 6916);
        assert_eq!(offset_of!(DuelEscrow, status), 6920);
        assert_eq!(offset_of!(DuelEscrow, n_cp), 6921);
        assert_eq!(offset_of!(DuelEscrow, out), 6923);
        assert_eq!(offset_of!(DuelEscrow, open_chal), 6925);
        assert_eq!(DUEL_SPACE, 6944);
        assert_eq!(GHOST_SPACE, 152);
    }
}
