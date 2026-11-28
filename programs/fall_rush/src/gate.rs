//! Arena W3: gated mode (`docs/arena/interfaces/program-gated.md` v1). Compiled only with `--features arena`.
//!
//! Agents decide one intent per beat; the World stays paused at a beat boundary (`gate_reached`) until
//! `advance_beat` applies the revealed intents. `tick` / `crank` run the beat and stop at the next boundary, which the
//! program finds itself with rush-core's `beat_boundary` (G-1). The live build has none of this: every hook into
//! existing code is a `#[cfg(feature = "arena")]` statement, and the gated tick is a separate copy of the tick body
//! (`tick_inner_gated`) so the realtime path stays as it is.
//!
//! State lives in fixed tails after the existing structs (interface §2): `ArenaGate` after `Arena`, an 8-entry
//! `IntentRec` ring after `InputBuf`. Accounts of this program are created at the full size, so no realloc.

use anchor_lang::prelude::*;
use rush_core::bots::intent::{self, BeatMark, Intent};
use rush_core::config::MovementParams;
use rush_core::input::InputCmd;
use rush_core::mapblob::MapView;
use rush_core::world::{StepEvents, World};

use crate::errors::FallRushError;
use crate::sim::{self, arena_status, tick_code, Arena, InputBuf, WorldAcc, MAP_LOBBY_SLOT, MAP_SLOTS, N, RING};

/// Account offset of the `ArenaGate` tail (8 discriminator + `Arena`).
pub const ARENA_TAIL_OFF: usize = 8 + core::mem::size_of::<Arena>();
pub const ARENA_TAIL_END: usize = ARENA_TAIL_OFF + core::mem::size_of::<ArenaGate>();
/// Account offset of the intent ring (8 discriminator + `InputBuf`).
pub const RING_OFF: usize = 8 + core::mem::size_of::<InputBuf>();
pub const RING_N: usize = 8;
pub const RING_END: usize = RING_OFF + RING_N * core::mem::size_of::<IntentRec>();

pub mod mode {
    pub const REALTIME: u8 = 0;
    pub const GATED: u8 = 1;
}

/// `ArenaGate::over` (v1.2, P6).
pub mod over {
    pub const RUNNING: u8 = 0;
    pub const DONE: u8 = 1;
    pub const ABORTED: u8 = 2;
}

pub mod rec_state {
    pub const EMPTY: u8 = 0;
    pub const COMMITTED: u8 = 1;
    pub const REVEALED: u8 = 2;
}

/// The gated tick's no-op code (interface §4): the World is paused at a beat boundary.
pub const TICK_GATED: u8 = 5;
pub const DEFAULT_WINDOW_MS: u32 = 10_000;
pub const DOMAIN: &[u8; 24] = b"fallrush-arena-intent-v1";
/// `Intent::AUTO.to_bytes()`.
pub const AUTO_BYTES: [u8; 2] = [0, 0xFF];

#[zero_copy]
#[repr(C)]
pub struct ArenaGate {
    pub gate_mode: u8,
    pub gate_reached: u8,
    pub agent_mask: u16,
    pub beat: u32,
    pub gate_tick: u32,
    pub window_slots: u32,
    pub beat_deadline_slot: u64,
    pub commit_mask: u16,
    pub reveal_mask: u16,
    pub elig_mask: u16,
    pub live_mask: u16,
    pub auto_mask: u16,
    pub drop_cut: u8,
    /// v1.2 CP-07 (offset 1467): `DropQueue.count` announced at the last advance; enters the World one beat later.
    pub drop_next: u8,
    pub cur_intents: [[u8; 2]; N],
    pub mark_tick: u32,
    pub mark_wave: i32,
    pub mark_phase: u8,
    pub mark_floor: [u8; N],
    pub _pad1: [u8; 7],
    pub beat_open_slot: u64,
    pub vault: Pubkey,
    /// v1.2 (P6): 0 = the match runs; [`over::DONE`] once the gated tick reached the director's DONE;
    /// [`over::ABORTED`] once a crank saw the Match Aborted. Commit / reveal / advance refuse (`MatchOver`) when set.
    pub over: u8,
    pub _reserved: [u8; 63],
}

#[zero_copy]
#[repr(C)]
pub struct IntentRec {
    pub beat: u32,
    pub commit: [u8; 32],
    pub code: u8,
    pub arg: i8,
    pub state: u8,
    pub _pad: u8,
}

impl ArenaGate {
    pub fn mark(&self) -> BeatMark {
        BeatMark { tick: self.mark_tick, phase: self.mark_phase, floor: self.mark_floor, wave: self.mark_wave }
    }
    pub fn set_mark(&mut self, m: &BeatMark) {
        self.mark_tick = m.tick;
        self.mark_phase = m.phase;
        self.mark_floor = m.floor;
        self.mark_wave = m.wave;
    }
}

// Interface v1 §2 offsets (account offsets = tail offset + field offset).
const _: () = assert!(core::mem::size_of::<ArenaGate>() == 192);
const _: () = assert!(ARENA_TAIL_OFF == 1432);
const _: () = assert!(core::mem::offset_of!(ArenaGate, beat) == 4);
const _: () = assert!(core::mem::offset_of!(ArenaGate, beat_deadline_slot) == 16);
const _: () = assert!(core::mem::offset_of!(ArenaGate, cur_intents) == 36);
const _: () = assert!(core::mem::offset_of!(ArenaGate, mark_tick) == 60);
const _: () = assert!(core::mem::offset_of!(ArenaGate, mark_floor) == 69);
const _: () = assert!(core::mem::offset_of!(ArenaGate, beat_open_slot) == 88);
const _: () = assert!(core::mem::offset_of!(ArenaGate, vault) == 96);
const _: () = assert!(core::mem::offset_of!(ArenaGate, over) == 128);
const _: () = assert!(ARENA_TAIL_END == 1624);
const _: () = assert!(core::mem::size_of::<IntentRec>() == 40);
const _: () = assert!(RING_OFF == 248);
const _: () = assert!(RING_END == 568);

// ------------------------------------------------------------------ errors and events

// Anchor's IDL builder allows one `#[error_code]` enum per program, so the IDL build (feature `idl-build`, never a
// deployed build) takes `ArenaError` as a plain enum with the same variants and codes; `scripts/w3-idl.sh` adds the
// 61xx entries to the IDL from this list. Deployed builds expand exactly the `#[error_code]` enum.
macro_rules! arena_errors {
    ($($(#[$m:meta])* $v:ident,)*) => {
        #[cfg(not(feature = "idl-build"))]
        #[error_code(offset = 6100)]
        pub enum ArenaError {
            $($(#[$m])* $v,)*
        }
        #[cfg(feature = "idl-build")]
        #[derive(Debug, Clone, Copy)]
        pub enum ArenaError {
            $($v,)*
        }
    };
}

arena_errors! {
    #[msg("Arena is not running in gated mode")]
    GateOff,
    #[msg("Beat is not the arena's open beat")]
    WrongBeat,
    #[msg("Slot is not an agent seat (or the seat is taken)")]
    NotAgentSeat,
    #[msg("Slot is out of the match")]
    SlotOut,
    #[msg("Intent already committed for this beat")]
    AlreadyCommitted,
    #[msg("Decision window closed")]
    CommitClosed,
    #[msg("No commitment for this beat")]
    NoCommit,
    #[msg("Reveal does not match the commitment")]
    BadRevealHash,
    #[msg("Reveals are not open yet")]
    RevealNotOpen,
    #[msg("Intent already revealed")]
    AlreadyRevealed,
    #[msg("The previous beat is still running")]
    GateNotReached,
    #[msg("Decision window open: a live seat has not revealed")]
    DecisionOpen,
    #[msg("Match is over")]
    MatchOver,
    #[msg("Gated-mode argument or arena state invalid")]
    GateBadArg,
    #[msg("advance_beat needs the arena's DropQueue PDA")]
    BadDropQueue,
    #[msg("Crown claim refused (signature, key, message, callsign or state)")]
    BadClaim,
    #[msg("Crown already claimed")]
    AlreadyClaimed,
    #[msg("Duel arg")]
    DuelBadArg,
    #[msg("Duel state")]
    DuelState,
    #[msg("Duel map")]
    DuelBadMap,
    #[msg("Duel checkpoint")]
    DuelBadCheckpoint,
    #[msg("Duel log")]
    DuelBadLog,
    #[msg("Duel run")]
    DuelBadRun,
}

#[cfg(feature = "idl-build")]
impl ArenaError {
    pub fn name(&self) -> String {
        format!("{self:?}")
    }
}
#[cfg(feature = "idl-build")]
impl core::fmt::Display for ArenaError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}
#[cfg(feature = "idl-build")]
impl From<ArenaError> for u32 {
    fn from(e: ArenaError) -> u32 {
        6100 + e as u32
    }
}
#[cfg(feature = "idl-build")]
impl From<ArenaError> for anchor_lang::error::Error {
    fn from(e: ArenaError) -> Self {
        anchor_lang::error::Error::from(anchor_lang::error::AnchorError {
            error_name: format!("{e:?}"),
            error_code_number: 6100 + e as u32,
            error_msg: String::new(),
            error_origin: None,
            compared_values: None,
        })
    }
}

#[event]
pub struct GatedStart {
    pub arena: Pubkey,
    pub match_account: Pubkey,
    pub agent_mask: u16,
    pub core_version: u16,
    pub window_slots: u32,
    pub deadline_slot: u64,
}

#[event]
pub struct GateReached {
    pub arena: Pubkey,
    pub beat: u32,
    pub tick: u32,
}

// ------------------------------------------------------------------ tail access

/// The gate tail of an Arena account's data (`None` if the account is too short).
pub fn gate_of(d: &[u8]) -> Option<&ArenaGate> {
    d.get(ARENA_TAIL_OFF..ARENA_TAIL_END).map(bytemuck::from_bytes)
}

pub fn gate_of_mut(d: &mut [u8]) -> Option<&mut ArenaGate> {
    d.get_mut(ARENA_TAIL_OFF..ARENA_TAIL_END).map(bytemuck::from_bytes_mut)
}

/// The intent ring of an InputBuf account's data.
pub fn ring_of_mut(d: &mut [u8]) -> Option<&mut [IntentRec; RING_N]> {
    d.get_mut(RING_OFF..RING_END).map(bytemuck::from_bytes_mut)
}

/// A copy of the gate of an Arena account of this program (`None`: not ours, wrong type or too short).
pub fn read_gate(info: &AccountInfo) -> Option<ArenaGate> {
    if info.owner != &crate::ID {
        return None;
    }
    let d = info.try_borrow_data().ok()?;
    if d.len() < ARENA_TAIL_END || d[..8] != *<Arena as anchor_lang::Discriminator>::DISCRIMINATOR {
        return None;
    }
    gate_of(&d).copied()
}

/// Is `accs[0]` (the tick's arena) in gated mode?
pub fn is_gated(accs: &[AccountInfo]) -> bool {
    accs.first().and_then(read_gate).is_some_and(|g| g.gate_mode == mode::GATED)
}

/// The gate of an Arena account, or `GateBadArg` when the account has no tail.
fn gate_req(info: &AccountInfo) -> Result<ArenaGate> {
    read_gate(info).ok_or(error!(ArenaError::GateBadArg))
}

fn with_gate_mut<R>(info: &AccountInfo, f: impl FnOnce(&mut ArenaGate) -> R) -> Result<R> {
    let mut d = info.try_borrow_mut_data()?;
    let g = gate_of_mut(&mut d).ok_or(error!(ArenaError::GateBadArg))?;
    Ok(f(g))
}

// ------------------------------------------------------------------ hooks into existing instructions

/// `join_lobby` (arena build): v1.2 (P8) humans play realtime arenas only, so a GATED arena refuses every
/// `join_lobby` (`GateBadArg`); in a realtime arena a human still cannot take a slot an agent holds (`SlotTaken`).
pub fn require_human_join(arena: &AccountInfo, slot: u8) -> Result<()> {
    if let Some(g) = read_gate(arena) {
        require!(g.gate_mode != mode::GATED, ArenaError::GateBadArg);
        require!((slot as usize) >= N || g.agent_mask >> slot & 1 == 0, FallRushError::SlotTaken);
    }
    Ok(())
}

/// `start_final` / `schedule_ticks` (arena build): not in gated mode (gated matches start with `start_sim` and are
/// driven by the bridge's cranks, not by timed tasks).
pub fn require_realtime(arena: &AccountInfo) -> Result<()> {
    if let Some(g) = read_gate(arena) {
        require!(g.gate_mode != mode::GATED, ArenaError::GateBadArg);
    }
    Ok(())
}

/// `open_lobby` (arena build): clears the per-match gate state (mode and window stay) and the intent rings.
pub fn on_open_lobby(arena: &AccountInfo, inputs: &[AccountInfo]) -> Result<()> {
    if read_gate(arena).is_none() {
        return Ok(());
    }
    with_gate_mut(arena, |g| {
        let (m, win, vault) = (g.gate_mode, g.window_slots, g.vault);
        *g = bytemuck::Zeroable::zeroed();
        g.gate_mode = m;
        g.window_slots = win;
        g.vault = vault;
        g.cur_intents = [AUTO_BYTES; N];
    })?;
    for info in inputs {
        let mut d = info.try_borrow_mut_data()?;
        if let Some(r) = ring_of_mut(&mut d) {
            *r = bytemuck::Zeroable::zeroed();
        }
    }
    Ok(())
}

/// `abort_arena` (arena build, v1.2 P6): on a GATED arena also `over = ABORTED`, so `[abort_match, abort_arena]` in
/// one transaction leaves the same state as the crank path (`over == 2`; commit / reveal / advance then fail
/// `GateOff` first, as the arena is no longer RUNNING). `open_lobby` clears it.
pub fn on_abort_arena(arena: &AccountInfo) -> Result<()> {
    match read_gate(arena) {
        Some(g) if g.gate_mode == mode::GATED => with_gate_mut(arena, |g| g.over = over::ABORTED),
        _ => Ok(()),
    }
}

// ------------------------------------------------------------------ set_gate / join_agent

/// `set_gate(gate_mode, window_ms)`: authority; arena not running.
pub fn set_gate(ctx: Context<crate::GateAuth>, gate_mode: u8, window_ms: u32) -> Result<()> {
    let arena_info = ctx.accounts.arena.to_account_info();
    let g0 = gate_req(&arena_info)?;
    let (slot_ms, humans) = {
        let a = ctx.accounts.arena.load()?;
        keq!(a.authority, ctx.accounts.authority.key(), FallRushError::Unauthorized);
        require!(a.status != arena_status::RUNNING, FallRushError::BadArenaState);
        (a.slot_ms.max(1) as u32, a.human_mask)
    };
    require!(gate_mode == mode::REALTIME || gate_mode == mode::GATED, ArenaError::GateBadArg);
    // v1.2 (P7): no switch back to realtime while agents hold seats (their owners would block humans); open_lobby
    // clears agent_mask first. (P8): no switch to gated while humans hold seats.
    require!(gate_mode == mode::GATED || g0.agent_mask == 0, ArenaError::GateBadArg);
    require!(gate_mode == mode::REALTIME || humans == 0, ArenaError::GateBadArg);
    let ms = if window_ms == 0 { DEFAULT_WINDOW_MS } else { window_ms };
    let win = ms.div_ceil(slot_ms).max(1);
    with_gate_mut(&arena_info, |g| {
        g.gate_mode = gate_mode;
        g.window_slots = win;
    })
}

/// `join_agent(slot, wallet, callsign)`: the authority seats an agent. `seat` becomes the slot's InputBuf writer
/// (commits); with a `SessionTokenV2` the join_lobby checks apply (`session_signer == seat`, `authority == wallet`).
/// The World sees a bot seat (roster `bot:<slot>`); `human_mask` stays untouched. W3c: `Arena.wallets[slot] = wallet`
/// (the agent's Crown claim key, bound by the authority) and the callsign's id16 goes into the Match's receipt
/// extension (vault.rs). Every other read of `wallets[]` is guarded by `human_mask`, so roster and World are unchanged.
pub fn join_agent(ctx: Context<crate::JoinAgent>, slot: u8, wallet: Pubkey, callsign: [u8; 32]) -> Result<()> {
    let ainfo = ctx.accounts.arena.to_account_info();
    let g = gate_req(&ainfo)?;
    require!(g.gate_mode == mode::GATED, ArenaError::GateOff);
    let seat = ctx.accounts.seat.key();
    let token_key = match &ctx.accounts.session_token {
        Some(t) => {
            crate::sim_session_check(t, &seat, &wallet)?;
            t.key()
        }
        None => Pubkey::default(),
    };
    let s = slot as usize;
    {
        let mut a = ctx.accounts.arena.load_mut()?;
        keq!(a.authority, ctx.accounts.authority.key(), FallRushError::Unauthorized);
        require!(a.status == arena_status::LOBBY, FallRushError::BadArenaState);
        require!(s < N, FallRushError::InvalidSlot);
        require!((a.human_mask | g.agent_mask) >> s & 1 == 0, ArenaError::NotAgentSeat);
        require!(seat != Pubkey::default() && !a.owners.contains(&seat), FallRushError::AlreadyJoined);
        keq!(a.inputs[s], ctx.accounts.input.key(), FallRushError::InvalidSlot);
        keq!(a.match_account, ctx.accounts.match_account.key(), FallRushError::BadArenaState);
        a.owners[s] = seat;
        // W3c: the claim key (CP-02: authority-bound, disclosed); write_receipt copies it into the receipt
        a.wallets[s] = wallet;
        let mut ib = ctx.accounts.input.load_mut()?;
        ib.owner = seat;
        ib.token = token_key;
    }
    // v1.2 (P5): the seat's intent ring starts empty for this match, whether or not open_lobby was passed this
    // InputBuf. Every seat that can commit (agent_mask) went through here in this lobby, so no old record survives.
    {
        let iinfo = ctx.accounts.input.to_account_info();
        let mut d = iinfo.try_borrow_mut_data()?;
        let r = ring_of_mut(&mut d).ok_or(error!(ArenaError::GateBadArg))?;
        *r = bytemuck::Zeroable::zeroed();
    }
    crate::vault::on_join(&mut ctx.accounts.match_account, s, &wallet, &callsign)?;
    with_gate_mut(&ainfo, |g| g.agent_mask |= 1 << s)
}

// ------------------------------------------------------------------ start_sim (gated)

/// After `sim::start_sim` in gated mode: agent seats at tier GOOD + the Rush League (`set_league`), the World paused
/// at its start tick with beat 0 open. Returns (tick, `dir.alive`).
pub fn start_gated(wa: &mut WorldAcc, agent_mask: u16) -> Result<(u32, u16)> {
    let mut w = sim::heap_world();
    require!(w.load_from(&wa.world[..wa.len as usize]), FallRushError::BadArenaState);
    let mut s = 0;
    while s < N {
        if agent_mask >> s & 1 == 1 {
            w.players[s].bot.tier = rush_core::bots::tier::GOOD;
        }
        s += 1;
    }
    intent::set_league(&mut w, agent_mask);
    let n = w.to_bytes(&mut wa.world);
    wa.len = n as u32;
    Ok((w.tick, w.dir.alive))
}

/// The gate tail at a gated start.
pub fn open_first_beat(g: &mut ArenaGate, tick: u32, alive: u16, now: u64) {
    g.gate_reached = 1;
    g.beat = 0;
    g.gate_tick = tick;
    g.commit_mask = 0;
    g.reveal_mask = 0;
    g.elig_mask = g.agent_mask & alive;
    g.live_mask = 0;
    g.auto_mask = 0;
    g.drop_cut = 0;
    g.drop_next = 0;
    g.cur_intents = [AUTO_BYTES; N];
    g.set_mark(&BeatMark::default());
    g.beat_open_slot = now;
    g.beat_deadline_slot = now.saturating_add(g.window_slots as u64);
}

/// `start_sim` (arena build, gated arena): the existing handler's checks and `sim::start_sim`, then the gated set-up.
pub fn start_sim_gated(ctx: Context<crate::StartSim>) -> Result<()> {
    start_gated_match(ctx, None)
}

/// `start_final(slots)` on a gated arena (interface v1.1, `rounds: final_only`): a Dealt match starts straight at the
/// Final. The World rule of the live `start_final`: `director::start_final` with exactly the listed slots alive and
/// every other slot eliminated in round 3 (reason 0); then gated beats from the Final's intro. Unlike the live Final
/// there are no Classic rounds before it, so the Match must be Dealt (not round 3 RoundResolved), the roster is the
/// gated `start_sim`'s ("bot:<slot>" / wallets) and the Match is mirrored as a full on-chain match (no
/// `MATCH_FINAL_MODE`): slots, round and champion all come from the director.
pub fn start_final_gated(ctx: Context<crate::StartSim>, slots: [u8; 3]) -> Result<()> {
    let mut alive = 0u16;
    for &s in &slots {
        require!((s as usize) < N, FallRushError::SlotNotAlive);
        alive |= 1 << s;
    }
    require!(alive.count_ones() == 3, FallRushError::InvalidChampion);
    start_gated_match(ctx, Some(alive))
}

/// The roster hash of `sim::start_sim` (humans by wallet, every other slot "bot:<slot>").
fn roster_hash(arena: &Arena, h: &mut sim::ProgHasher) -> [u8; 32] {
    let ids: [[u8; 6]; N] = core::array::from_fn(|s| {
        let mut b = *b"bot:\0\0";
        if s < 10 {
            b[4] = b'0' + s as u8;
        } else {
            b[4] = b'1';
            b[5] = b'0' + (s - 10) as u8;
        }
        b
    });
    let wallets: [[u8; 32]; N] = core::array::from_fn(|i| arena.wallets[i].to_bytes());
    let entries: [rush_core::transcript::RosterEntry; N] = core::array::from_fn(|i| {
        let human = arena.human_mask >> i & 1 == 1;
        let id: &[u8] = if i < 10 { &ids[i][..5] } else { &ids[i][..6] };
        rush_core::transcript::RosterEntry { bot: !human, user_id: if human { &wallets[i][..] } else { id }, wallet: if human { Some(&wallets[i]) } else { None } }
    });
    rush_core::transcript::roster_hash(h, &entries)
}

/// The Final World of a gated `final_only` start, written over the one `sim::start_sim` just wrote (same lobby, seed
/// and roster; every WorldAcc field `start_sim` set stays valid except the World and its mirrors).
fn final_world(arena: &Arena, wa: &mut WorldAcc, seed: &[u8; 32], lobby: &[u8], alive: u16) -> Result<()> {
    let v = MapView::new(lobby).map_err(|_| error!(FallRushError::BadMap))?;
    let mut w = sim::heap_world();
    w.reset(&v, rush_core::config_data::MOVEMENT_V4.tick_rate_hz as u32);
    let mut s = 0;
    while s < N {
        if arena.human_mask >> s & 1 == 1 {
            w.add_player(&v, s, false);
        }
        s += 1;
    }
    let mut h = sim::ProgHasher;
    let rh = roster_hash(arena, &mut h);
    rush_core::rules::director::start_final(&mut w, &v, seed, N as u8, &rh, alive, &[0; N], &mut h);
    let n = w.to_bytes(&mut wa.world);
    wa.len = n as u32;
    wa.tick = w.tick;
    wa.phase = w.dir.phase;
    wa.round = w.dir.round;
    wa.round_phase = w.round.phase;
    Ok(())
}

fn start_gated_match(ctx: Context<crate::StartSim>, final_alive: Option<u16>) -> Result<()> {
    let ainfo = ctx.accounts.arena.to_account_info();
    let g0 = gate_req(&ainfo)?;
    let (tick, alive, mkey, core) = {
        let mut a = ctx.accounts.arena.load_mut()?;
        keq!(a.authority, ctx.accounts.authority.key(), FallRushError::Unauthorized);
        require!(a.status == arena_status::LOBBY, FallRushError::BadArenaState);
        keq!(a.match_account, ctx.accounts.match_account.key(), FallRushError::BadArenaState);
        keq!(a.maps[MAP_LOBBY_SLOT], ctx.accounts.lobby_map.key(), FallRushError::BadMap);
        // W3c (review M2): the econ accounts the receipt needs exist (remaining: drop_queue, market_0 … market_4)
        crate::vault::require_econ(&ainfo, a.id, ctx.remaining_accounts)?;
        // v1.2 (P8): an all-bot roster apart from the agents: no human in a gated match
        require!(g0.agent_mask != 0 && a.human_mask == 0 && g0.window_slots > 0, ArenaError::GateBadArg);
        let info = ctx.accounts.lobby_map.to_account_info();
        let d = info.try_borrow_data()?;
        let lobby = sim::map_bytes(&info, &d).ok_or(error!(FallRushError::BadMap))?;
        let mut w = ctx.accounts.world.load_mut()?;
        keq!(w.arena, ctx.accounts.arena.key(), FallRushError::BadArenaState);
        let m = &mut ctx.accounts.match_account;
        require!(m.flags & sim::MATCH_SIM_STARTED == 0, FallRushError::InvalidStatus);
        m.flags |= sim::MATCH_SIM_STARTED;
        sim::start_sim(&mut a, &mut w, m, lobby)?;
        crate::vault::on_gated_start(m);
        if let Some(alive) = final_alive {
            final_world(&a, &mut w, &m.vrf_seed, lobby, alive)?;
        }
        let (tick, alive) = start_gated(&mut w, g0.agent_mask)?;
        (tick, alive, a.match_account, u16::from_le_bytes(w.core_version))
    };
    let now = Clock::get()?.slot;
    let g = with_gate_mut(&ainfo, |g| {
        open_first_beat(g, tick, alive, now);
        *g
    })?;
    emit!(GatedStart { arena: ainfo.key(), match_account: mkey, agent_mask: g.agent_mask, core_version: core, window_slots: g.window_slots, deadline_slot: g.beat_deadline_slot });
    Ok(())
}

// ------------------------------------------------------------------ gated tick / crank

/// `tick()` / `crank(budget)` on a gated arena (same accounts; the arena must be writable). Never fails.
pub fn tick_gated(accs: &[AccountInfo], budget: u32) -> Result<()> {
    let (code, hit, aborted) = tick_inner_gated(accs, budget);
    if aborted {
        // v1.2 (P6): a crank that sees the Match Aborted closes commit / reveal / advance (MatchOver) even before
        // the bridge's abort_arena lands (the arena is writable here: checked first in tick_inner_gated)
        let _ = with_gate_mut(&accs[0], |g| g.over = over::ABORTED);
    }
    if let Some((beat, tick, alive, done)) = hit {
        let now = Clock::get().map(|c| c.slot).unwrap_or(0);
        let ok = with_gate_mut(&accs[0], |g| {
            g.gate_reached = 1;
            g.gate_tick = tick;
            // v1.1: elig_mask from the gate World (final), so a seat knocked out during the beat never holds up
            // the next beat's reveals
            g.elig_mask = g.agent_mask & alive;
            // v1.2 (P4): the decision window never closes less than `window_slots` after the gate, however long the
            // beat took to crank (so neither a long Skill beat nor a bundled crank-to-gate + advance forces AUTO)
            g.beat_deadline_slot = g.beat_deadline_slot.max(now.saturating_add(g.window_slots as u64));
            if done {
                g.over = over::DONE;
            }
        })
        .is_ok();
        if ok {
            emit!(GateReached { arena: accs[0].key(), beat, tick });
        }
    }
    if let Some(mut w) = accs.get(1).and_then(sim::zero_copy_mut::<WorldAcc>) {
        w.executions = w.executions.wrapping_add(1);
        w.last_code = code;
    }
    if code != tick_code::RAN {
        msg!("tick no-op {}", code);
    }
    Ok(())
}

/// The realtime `tick_inner` with the gated rules (interface §4): no-op at the gate, intents from the gate tail on
/// every part, no real-time gate, Chaos Drops only at a beat's first tick up to `drop_cut`, and `beat_boundary` after
/// each completed tick (v1.1: or the tick the director reaches DONE). Returns the code and, when the beat ended,
/// (beat that ended, tick, `dir.alive`).
#[inline(never)]
fn tick_inner_gated(accs: &[AccountInfo], budget: u32) -> (u8, Option<(u32, u32, u16, bool)>, bool) {
    // v1.2 (P3): Arena, World, EventLog and Match all writable, else a no-op (a read-only Match or EventLog would skip
    // the phase-change mirror / events for good)
    if accs.len() < 9 + N || !(accs[0].is_writable && accs[1].is_writable && accs[2].is_writable && accs[3].is_writable) {
        return (tick_code::BAD_ACCOUNTS, None, false);
    }
    // v1.2 (P3, review M1): the EventLog must be this arena's (else events would land in another arena's log, or be
    // skipped for good when another account, e.g. the World again, sits in its place)
    if !evlog_of(&accs[2], &accs[0]) {
        return (tick_code::BAD_ACCOUNTS, None, false);
    }
    let g = match read_gate(&accs[0]) {
        Some(g) => g,
        None => return (tick_code::BAD_ACCOUNTS, None, false),
    };
    let arena = match sim::zero_copy_ref::<Arena>(&accs[0]) {
        Some(a) => a,
        None => return (tick_code::BAD_ACCOUNTS, None, false),
    };
    if arena.status != arena_status::RUNNING {
        return (tick_code::NOT_RUNNING, None, false);
    }
    let mut wa = match sim::zero_copy_mut::<WorldAcc>(&accs[1]) {
        Some(w) => w,
        None => return (tick_code::BAD_ACCOUNTS, None, false),
    };
    if wa.arena != accs[0].key() || arena.match_account != accs[3].key() {
        return (tick_code::BAD_ACCOUNTS, None, false);
    }
    // harden #12 (as the realtime tick_inner): an aborted match never ticks again, before any gate logic
    if sim::match_aborted(&accs[3]) {
        return (tick_code::NOT_RUNNING, None, g.over != over::ABORTED);
    }
    let mut k = 0;
    while k < MAP_SLOTS {
        if accs[4 + k].key() != arena.maps[k] {
            return (tick_code::BAD_ACCOUNTS, None, false);
        }
        k += 1;
    }
    let part = wa.part_pending;
    // gating only at tick boundaries: a tick in progress always finishes
    if part == 0 && g.gate_reached != 0 {
        return (TICK_GATED, None, false);
    }
    let clock = match Clock::get() {
        Ok(c) => c,
        Err(_) => return (tick_code::BAD_STATE, None, false),
    };
    if part == 0 && wa.ticks_run == 0 {
        wa.start_slot = clock.slot;
    }
    let mut w = sim::heap_world();
    if !w.load_from(&wa.world[..wa.len as usize]) {
        return (tick_code::BAD_STATE, None, false);
    }
    // the running beat's intents (inputs beside the World; never written back)
    let mut s = 0;
    while s < N {
        w.intents[s] = Intent::from_bytes(g.cur_intents[s]);
        s += 1;
    }
    let mut h = sim::ProgHasher;
    let map_slot = |w: &World| -> usize {
        let id = if w.round_index >= 1 { w.map_key } else { rush_core::deal::LOBBY };
        if (id as usize) < 4 {
            id as usize
        } else {
            MAP_LOBBY_SLOT
        }
    };
    if part == 0 {
        let next = w.tick.wrapping_add(1);
        let mut some = 0u16;
        let mut s = 0;
        while s < N {
            let info = &accs[9 + s];
            if info.key() != arena.inputs[s] {
                return (tick_code::BAD_ACCOUNTS, None, false);
            }
            wa.cur[s] = [0; 4];
            if arena.human_mask >> s & 1 == 1 {
                if let Some(ib) = sim::zero_copy_ref::<InputBuf>(info) {
                    let e = &ib.ring[next as usize % RING];
                    if e.tick == next {
                        wa.cur[s] = e.input;
                        some |= 1 << s;
                        wa.applied_tick[s] = next;
                    }
                }
            }
            s += 1;
        }
        wa.cur_some = some;
        if let Some(id) = rush_core::rules::director::needs_map(&w) {
            let ms = if (id as usize) < 4 { id as usize } else { MAP_LOBBY_SLOT };
            let d = match accs[4 + ms].try_borrow_data() {
                Ok(d) => d,
                Err(_) => return (tick_code::BAD_STATE, None, false),
            };
            let mb = match sim::map_bytes(&accs[4 + ms], &d) {
                Some(b) => b,
                None => return (tick_code::BAD_STATE, None, false),
            };
            let v = match MapView::new(mb) {
                Ok(v) => v,
                Err(_) => return (tick_code::BAD_STATE, None, false),
            };
            rush_core::rules::director::load_round(&mut w, &v, &mut h);
        }
        // G-5: Chaos Drops enter only at the beat's first tick, up to the count taken at `advance_beat`.
        // v1.2 (P1): when that cut is ahead of what the World holds, the crank must bring this arena's DropQueue, else
        // it is a no-op (a crank without it would skip purchases the buyers paid for, for good).
        if w.tick == g.mark_tick && g.drop_cut as usize > rush_core::drops::queued(&w.drop_queue) {
            match accs.get(9 + N).filter(|d| drop_queue_of(d, &accs[0], &arena)) {
                Some(dqi) => ingest_drops_cut(dqi, &accs[0], &arena, &mut w, g.drop_cut),
                None => return (tick_code::BAD_ACCOUNTS, None, false),
            }
        }
    }
    let ms = map_slot(&w);
    let d = match accs[4 + ms].try_borrow_data() {
        Ok(d) => d,
        Err(_) => return (tick_code::BAD_STATE, None, false),
    };
    let mb = match sim::map_bytes(&accs[4 + ms], &d) {
        Some(b) => b,
        None => return (tick_code::BAD_STATE, None, false),
    };
    let v = match MapView::new(mb) {
        Ok(v) => v,
        Err(_) => return (tick_code::BAD_STATE, None, false),
    };
    let mut inputs = [None; N];
    let mut s = 0;
    while s < N {
        if wa.cur_some >> s & 1 == 1 {
            let b = wa.cur[s];
            inputs[s] = Some(InputCmd { move_x: b[0] as i8, move_y: b[1] as i8, buttons: b[2], cam_yaw: (b[3] as u16) << 8 });
        }
        s += 1;
    }
    let mut sc = sim::heap_scene(v);
    let mut ev: Box<StepEvents> = Box::default();
    let params = MovementParams::default();
    let phase_before = w.dir.phase;
    let next = rush_core::world::step_slice(&mut w, &inputs, &v, &params, &mut h, &mut ev, &mut sc, part, budget);
    drop(sc);
    let n = w.to_bytes(&mut wa.world);
    wa.len = n as u32;
    wa.tick = w.tick;
    wa.budget_hit = wa.budget_hit.wrapping_add(ev.capped as u64);
    if part == 0 {
        wa.last_slot = clock.slot;
    }
    wa.part_pending = next;
    if next == 0 {
        wa.ticks_run = wa.ticks_run.wrapping_add(1);
    }
    wa.phase = w.dir.phase;
    wa.round = w.dir.round;
    wa.round_phase = w.round.phase;
    if ev.n > 0 {
        if let Some(mut log) = sim::zero_copy_mut::<sim::EventLog>(&accs[2]) {
            let mut i = 0;
            while i < ev.n.min(rush_core::world::MAX_EVENTS) {
                let e = ev.ev[i];
                let hd = log.head as usize % sim::EV_N;
                log.e[hd] = sim::EvE { tick: e.tick, seq: e.seq, arg: e.arg, kind: e.kind, tag: e.tag, slot: e.slot, _pad: e.round };
                log.head = log.head.wrapping_add(1);
                i += 1;
            }
        }
    }
    if w.dir.phase != phase_before {
        sim::mirror_match(&accs[3], &w);
    }
    // G-1: the program ends the beat (after a completed tick only); v1.1: also at the tick the director reaches DONE
    let done = w.dir.phase >= rush_core::rules::director::phase::DONE;
    let hit = if next == 0 && (done || intent::beat_boundary(&w, &v, &g.mark())) { Some((g.beat.wrapping_sub(1), w.tick, w.dir.alive, done)) } else { None };
    (tick_code::RAN, hit, false)
}

/// CP-07 (econ `FinalView::gated_lock`): on a GATED arena the Champion market is closed while the World is in RUSH or
/// while the open beat has any reveal (reveals are public, and in COUNTDOWN they can open before the first RUSH beat).
pub fn champion_locked(arena: &AccountInfo, w: &WorldAcc) -> bool {
    read_gate(arena).is_some_and(|g| g.gate_mode == mode::GATED && (w.round_phase == rush_core::rules::phase::RUSH || g.reveal_mask != 0))
}

/// CP-07 (c) (econ `buy_drop`, arena build): on a GATED arena a purchase must be able to land: it enters the World two
/// advances after it is bought (announced at the next one, cut at the one after), so it is refused once the match
/// can have no more advance (`over` set: DONE or aborted). The end of the Final itself cannot be known at purchase
/// time (it ends when one finalist is left), so a purchase in the Final's last two beats can still be lost:
/// interface §13 / markets.md §10.3 (refund).
pub fn require_drop_can_land(arena: &AccountInfo) -> Result<()> {
    if let Some(g) = read_gate(arena) {
        if g.gate_mode == mode::GATED {
            require!(g.over == over::RUNNING, FallRushError::DropClosed);
        }
    }
    Ok(())
}

/// Is `info` the EventLog of `arena` (program-owned, discriminator, `log.arena == arena`)? Only `init_arena` creates
/// an EventLog, at the PDA `["ev", arena]`, and writes its arena there, so this is the one account that can pass.
pub fn evlog_of(info: &AccountInfo, arena: &AccountInfo) -> bool {
    sim::zero_copy_ref::<sim::EventLog>(info).is_some_and(|l| l.arena == arena.key())
}

/// Is `dqi` this arena's DropQueue for the arena's current match (program-owned, discriminator, arena and match)?
/// Only the program can create an account it owns and the DropQueue is the PDA `[DROPQ_SEED, arena]`, so this is the
/// one account that can pass.
fn drop_queue_of(dqi: &AccountInfo, arena_info: &AccountInfo, arena: &Arena) -> bool {
    sim::zero_copy_ref::<crate::econ::DropQueue>(dqi).is_some_and(|dq| dq.arena == arena_info.key() && dq.match_account == arena.match_account)
}

/// `sim::ingest_drops` with a cap: purchases `[queued, min(count, cut))` enter the World with the telegraph.
#[inline(never)]
fn ingest_drops_cut(dqi: &AccountInfo, arena_info: &AccountInfo, arena: &Arena, w: &mut World, cut: u8) {
    let dq = match sim::zero_copy_ref::<crate::econ::DropQueue>(dqi) {
        Some(d) => d,
        None => return,
    };
    if dq.arena != arena_info.key() || dq.match_account != arena.match_account {
        return;
    }
    let have = rush_core::drops::queued(&w.drop_queue);
    let mut i = have;
    let trigger = w.tick.wrapping_add(1).wrapping_add(rush_core::drops::TELEGRAPH);
    let end = (dq.count as usize).min(dq.buys.len()).min(cut as usize);
    while i < end {
        let k = dq.buys[i].kind;
        let arg = rush_core::drops::arg_for(w.hazard_seed, i as u8, k);
        if !rush_core::drops::enqueue(&mut w.drop_queue, k, arg, trigger) {
            break;
        }
        i += 1;
    }
}

// ------------------------------------------------------------------ W3b: commit / reveal / advance (interface §4)

#[event]
pub struct IntentCommitted {
    pub arena: Pubkey,
    pub beat: u32,
    pub slot: u8,
    pub commit: [u8; 32],
}

#[event]
pub struct IntentRevealed {
    pub arena: Pubkey,
    pub beat: u32,
    pub slot: u8,
    pub code: u8,
    pub arg: i8,
}

#[event]
pub struct BeatAdvanced {
    pub arena: Pubkey,
    /// The beat that now runs.
    pub beat: u32,
    pub start_tick: u32,
    /// Deadline of the next beat's decisions.
    pub deadline_slot: u64,
    pub live_mask: u16,
    pub auto_mask: u16,
    pub intents: [[u8; 2]; N],
    pub drop_cut: u8,
}

/// The commitment of interface §3.
pub fn commitment(arena: &Pubkey, match_account: &Pubkey, slot: u8, beat: u32, code: u8, arg: i8, salt: &[u8; 16]) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[DOMAIN, arena.as_ref(), match_account.as_ref(), &[slot], &beat.to_le_bytes(), &[code], &[arg as u8], salt]).to_bytes()
}

pub fn ring_of(d: &[u8]) -> Option<&[IntentRec; RING_N]> {
    d.get(RING_OFF..RING_END).map(bytemuck::from_bytes)
}

/// Arena checks shared by the three instructions: gated + running, `input` is the slot's InputBuf.
/// Returns (gate copy, match account).
fn gated_running(arena: &AccountLoader<Arena>, slot: u8, input: &Pubkey) -> Result<(ArenaGate, Pubkey)> {
    let g = gate_req(&arena.to_account_info())?;
    let a = arena.load()?;
    require!(g.gate_mode == mode::GATED && a.status == arena_status::RUNNING, ArenaError::GateOff);
    // v1.2 (P6): nothing to decide once the director reached DONE or a crank saw the Match Aborted
    require!(g.over == over::RUNNING, ArenaError::MatchOver);
    require!((slot as usize) < N, FallRushError::InvalidSlot);
    keq!(a.inputs[slot as usize], *input, FallRushError::InvalidSlot);
    Ok((g, a.match_account))
}

/// `commit_intent(slot, beat, commit)`: the seat key (`InputBuf.owner`, + its session token when set).
pub fn commit_intent(ctx: Context<crate::CommitIntent>, slot: u8, beat: u32, commit: [u8; 32]) -> Result<()> {
    let ainfo = ctx.accounts.arena.to_account_info();
    let (g, _) = gated_running(&ctx.accounts.arena, slot, &ctx.accounts.input.key())?;
    let s = slot as usize;
    require!(beat == g.beat, ArenaError::WrongBeat);
    require!(g.agent_mask >> s & 1 == 1, ArenaError::NotAgentSeat);
    require!(g.elig_mask >> s & 1 == 1, ArenaError::SlotOut);
    require!(Clock::get()?.slot < g.beat_deadline_slot, ArenaError::CommitClosed);
    {
        let ib = ctx.accounts.input.load()?;
        require!(ib.slot == slot && ib.arena == ainfo.key(), FallRushError::InvalidSlot);
        keq!(ib.owner, ctx.accounts.owner.key(), FallRushError::Unauthorized);
        // a session seat: the token must still be there (not revoked) and not expired, as submit_input (G-4)
        if ib.token != Pubkey::default() {
            let t = ctx.accounts.session_token.as_ref().ok_or(error!(FallRushError::SessionInvalid))?;
            keq!(t.key(), ib.token, FallRushError::SessionInvalid);
            require!(!t.is_expired()?, FallRushError::SessionInvalid);
        }
    }
    {
        let iinfo = ctx.accounts.input.to_account_info();
        let mut d = iinfo.try_borrow_mut_data()?;
        let r = ring_of_mut(&mut d).ok_or(error!(ArenaError::GateBadArg))?;
        let e = &mut r[beat as usize % RING_N];
        require!(!(e.beat == beat && e.state >= rec_state::COMMITTED), ArenaError::AlreadyCommitted);
        *e = IntentRec { beat, commit, code: 0, arg: 0, state: rec_state::COMMITTED, _pad: 0 };
    }
    with_gate_mut(&ainfo, |g| g.commit_mask |= 1 << s)?;
    emit!(IntentCommitted { arena: ainfo.key(), beat, slot, commit });
    Ok(())
}

/// `reveal_intent(slot, beat, code, arg, salt)`: any payer (the preimage authorises).
pub fn reveal_intent(ctx: Context<crate::RevealIntent>, slot: u8, beat: u32, code: u8, arg: i8, salt: [u8; 16]) -> Result<()> {
    let ainfo = ctx.accounts.arena.to_account_info();
    let (g, mkey) = gated_running(&ctx.accounts.arena, slot, &ctx.accounts.input.key())?;
    let s = slot as usize;
    require!(beat == g.beat, ArenaError::WrongBeat);
    let open = g.commit_mask & g.elig_mask == g.elig_mask || Clock::get()?.slot >= g.beat_deadline_slot;
    require!(open, ArenaError::RevealNotOpen);
    {
        let iinfo = ctx.accounts.input.to_account_info();
        let mut d = iinfo.try_borrow_mut_data()?;
        let r = ring_of_mut(&mut d).ok_or(error!(ArenaError::GateBadArg))?;
        let e = &mut r[beat as usize % RING_N];
        require!(e.beat == beat && e.state >= rec_state::COMMITTED, ArenaError::NoCommit);
        require!(e.state != rec_state::REVEALED, ArenaError::AlreadyRevealed);
        require!(commitment(&ainfo.key(), &mkey, slot, beat, code, arg, &salt) == e.commit, ArenaError::BadRevealHash);
        e.code = code;
        e.arg = arg;
        e.state = rec_state::REVEALED;
    }
    with_gate_mut(&ainfo, |g| g.reveal_mask |= 1 << s)?;
    emit!(IntentRevealed { arena: ainfo.key(), beat, slot, code, arg });
    Ok(())
}

/// `advance_beat(beat)`: permissionless. remaining_accounts = map_0 … map_3, map_lobby, input_0 … input_11,
/// (drop_queue).
pub fn advance_beat<'info>(ctx: Context<'info, crate::AdvanceBeat<'info>>, beat: u32) -> Result<()> {
    let ainfo = ctx.accounts.arena.to_account_info();
    let rem = ctx.remaining_accounts;
    // v1.2 (P2): the arena's DropQueue PDA is required (whether or not it exists yet), so no caller can freeze drop_cut
    // by leaving it out
    require!(rem.len() >= MAP_SLOTS + N + 1, ArenaError::BadDropQueue);
    keq!(rem[MAP_SLOTS + N].key(), crate::econ::pda(&[crate::econ::DROPQ_SEED, ainfo.key.as_ref()]).0, ArenaError::BadDropQueue);
    let g = gate_req(&ainfo)?;
    let (cur, auto, live, mark, elig, cut, tick, wbeat) = {
        let a = ctx.accounts.arena.load()?;
        require!(g.gate_mode == mode::GATED && a.status == arena_status::RUNNING, ArenaError::GateOff);
        require!(g.over == over::RUNNING, ArenaError::MatchOver);
        require!(beat == g.beat, ArenaError::WrongBeat);
        let wa = ctx.accounts.world.load()?;
        keq!(wa.arena, ainfo.key(), FallRushError::BadArenaState);
        require!(g.gate_reached == 1 && wa.part_pending == 0, ArenaError::GateNotReached);
        require!(wa.phase < rush_core::rules::director::phase::DONE, ArenaError::MatchOver);
        let mut w = sim::heap_world();
        require!(w.load_from(&wa.world[..wa.len as usize]), FallRushError::BadArenaState);
        // the map of the gate tick (as the gated tick picks it)
        let id = if w.round_index >= 1 { w.map_key } else { rush_core::deal::LOBBY };
        let ms = if (id as usize) < 4 { id as usize } else { MAP_LOBBY_SLOT };
        keq!(rem[ms].key(), a.maps[ms], FallRushError::BadMap);
        let md = rem[ms].try_borrow_data()?;
        let mb = sim::map_bytes(&rem[ms], &md).ok_or(error!(FallRushError::BadMap))?;
        let v = MapView::new(mb).map_err(|_| error!(FallRushError::BadMap))?;
        // live = agent seats in play at the gate (RUSH only)
        let mut live = 0u16;
        if w.round.phase == rush_core::rules::phase::RUSH {
            let mut s = 0;
            while s < N {
                if g.agent_mask >> s & 1 == 1 && w.dir.alive >> s & 1 == 1 && rush_core::rules::simulates(&w, s) {
                    live |= 1 << s;
                }
                s += 1;
            }
        }
        require!(live & !g.reveal_mask == 0 || Clock::get()?.slot >= g.beat_deadline_slot, ArenaError::DecisionOpen);
        // G-3: validity against the gate World (the state the beat starts from)
        let mut cur = [AUTO_BYTES; N];
        let mut auto = 0u16;
        let mut s = 0;
        while s < N {
            if live >> s & 1 == 1 {
                let info = &rem[MAP_SLOTS + s];
                keq!(info.key(), a.inputs[s], FallRushError::InvalidSlot);
                let d = info.try_borrow_data()?;
                let mut ok = false;
                if info.owner == &crate::ID {
                    if let Some(r) = ring_of(&d) {
                        let e = &r[beat as usize % RING_N];
                        if e.beat == beat && e.state == rec_state::REVEALED {
                            let it = Intent::new(e.code, e.arg);
                            if intent::intent_valid(&w, s, it) {
                                cur[s] = it.to_bytes();
                                ok = true;
                            }
                        }
                    }
                }
                if !ok {
                    auto |= 1 << s;
                }
            }
            s += 1;
        }
        let mark = BeatMark::at(&w, &v);
        let elig = g.agent_mask & w.dir.alive;
        // G-5: the Chaos Drops this beat may take in
        // (the PDA key was checked above; a DropQueue that does not exist yet or belongs to another match = no change)
        // v1.2 CP-07: one-beat lag. The cut takes only what was announced at the previous advance; what is in the
        // DropQueue now is announced (drop_next) and enters at the next beat's first tick, so every purchase is public
        // for a whole beat before it can act
        let (mut cut, mut next) = (g.drop_cut, g.drop_next);
        if let Some(dq) = sim::zero_copy_ref::<crate::econ::DropQueue>(&rem[MAP_SLOTS + N]) {
            if dq.arena == ainfo.key() && dq.match_account == a.match_account {
                cut = next.min(dq.count);
                next = dq.count;
            }
        }
        (cur, auto, live, mark, elig, (cut, next), w.tick, beat)
    };
    let now = Clock::get()?.slot;
    let g2 = with_gate_mut(&ainfo, |g| {
        g.cur_intents = cur;
        g.auto_mask = auto;
        g.live_mask = live;
        g.set_mark(&mark);
        g.elig_mask = elig;
        g.drop_cut = cut.0;
        g.drop_next = cut.1;
        g.gate_tick = tick;
        g.gate_reached = 0;
        g.beat = wbeat.wrapping_add(1);
        g.commit_mask = 0;
        g.reveal_mask = 0;
        g.beat_open_slot = now;
        g.beat_deadline_slot = now.saturating_add(g.window_slots as u64);
        *g
    })?;
    emit!(BeatAdvanced { arena: ainfo.key(), beat: wbeat, start_tick: tick, deadline_slot: g2.beat_deadline_slot, live_mask: live, auto_mask: auto, intents: cur, drop_cut: cut.0 });
    Ok(())
}
