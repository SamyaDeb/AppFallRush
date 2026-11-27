//! Program events of the gated mode, decoded from the transaction logs (program-gated.md **v1.1 §8**, byte layouts
//! frozen). Each log line is `Program data: base64(disc ‖ payload)`, `disc = sha256("event:<Name>")[..8]`, payload
//! Borsh (little-endian, no padding). Sizes (payload, without the discriminator): GatedStart 80, IntentCommitted 69,
//! IntentRevealed 39, BeatAdvanced 77, GateReached 40. Checked against the committed IDL
//! (`schema/idl/fall_rush_arena.json`, a copy of `docs/arena/interfaces/fall_rush_arena.json` at `arena-w3`
//! `998bf93`) by `tests/events.rs`.
//!
//! The account state is authoritative; events are an indexing aid (a log can be truncated). The gateway uses them
//! for the "✓ on Solana" ticker: the bridge may forward raw `Program data:` lines to `/internal/v1/chain-events`.

use super::*;
use base64::Engine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramEvent {
    GatedStart { arena: [u8; 32], match_: [u8; 32], agent_mask: u16, core_version: u16, window_slots: u32, deadline_slot: u64 },
    IntentCommitted { arena: [u8; 32], beat: u32, slot: u8, commit: [u8; 32] },
    IntentRevealed { arena: [u8; 32], beat: u32, slot: u8, code: u8, arg: i8 },
    /// `beat` = the beat that now runs; `deadline_slot` = the next beat's decision deadline.
    BeatAdvanced { arena: [u8; 32], beat: u32, start_tick: u32, deadline_slot: u64, live_mask: u16, auto_mask: u16, intents: [[u8; 2]; MAX_PLAYERS], drop_cut: u8 },
    /// `beat` = the beat that ended.
    GateReached { arena: [u8; 32], beat: u32, tick: u32 },
}

pub const NAMES: [&str; 5] = ["GatedStart", "IntentCommitted", "IntentRevealed", "BeatAdvanced", "GateReached"];
pub const SIZES: [usize; 5] = [80, 69, 39, 77, 40];

/// `sha256("event:<name>")[..8]`.
pub fn disc(name: &str) -> [u8; 8] {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("event:{name}").as_bytes());
    h[..8].try_into().unwrap()
}

struct Rd<'a>(&'a [u8], usize);
impl Rd<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let v: [u8; N] = self.0[self.1..self.1 + N].try_into().unwrap();
        self.1 += N;
        v
    }
    fn u8(&mut self) -> u8 {
        self.take::<1>()[0]
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }
}

/// Decodes `disc ‖ payload`; `None` for another event, a wrong size or another program's data.
pub fn decode(data: &[u8]) -> Option<ProgramEvent> {
    if data.len() < 8 {
        return None;
    }
    let (d, p) = data.split_at(8);
    let i = NAMES.iter().position(|n| disc(n) == d)?;
    if p.len() != SIZES[i] {
        return None;
    }
    let mut r = Rd(p, 0);
    Some(match i {
        0 => ProgramEvent::GatedStart { arena: r.take(), match_: r.take(), agent_mask: r.u16(), core_version: r.u16(), window_slots: r.u32(), deadline_slot: r.u64() },
        1 => ProgramEvent::IntentCommitted { arena: r.take(), beat: r.u32(), slot: r.u8(), commit: r.take() },
        2 => ProgramEvent::IntentRevealed { arena: r.take(), beat: r.u32(), slot: r.u8(), code: r.u8(), arg: r.u8() as i8 },
        3 => ProgramEvent::BeatAdvanced {
            arena: r.take(),
            beat: r.u32(),
            start_tick: r.u32(),
            deadline_slot: r.u64(),
            live_mask: r.u16(),
            auto_mask: r.u16(),
            intents: core::array::from_fn(|_| r.take::<2>()),
            drop_cut: r.u8(),
        },
        _ => ProgramEvent::GateReached { arena: r.take(), beat: r.u32(), tick: r.u32() },
    })
}

/// A `Program data: <base64>` log line (or the bare base64).
pub fn decode_log(line: &str) -> Option<ProgramEvent> {
    let b = line.trim().strip_prefix("Program data:").unwrap_or(line).trim();
    decode(&base64::engine::general_purpose::STANDARD.decode(b).ok()?)
}

/// The inverse of [`decode`] (tests, the reference bridge).
pub fn encode(e: &ProgramEvent) -> Vec<u8> {
    let (name, mut v): (&str, Vec<u8>) = match e {
        ProgramEvent::GatedStart { arena, match_, agent_mask, core_version, window_slots, deadline_slot } => {
            ("GatedStart", [&arena[..], match_, &agent_mask.to_le_bytes(), &core_version.to_le_bytes(), &window_slots.to_le_bytes(), &deadline_slot.to_le_bytes()].concat())
        }
        ProgramEvent::IntentCommitted { arena, beat, slot, commit } => ("IntentCommitted", [&arena[..], &beat.to_le_bytes(), &[*slot], commit].concat()),
        ProgramEvent::IntentRevealed { arena, beat, slot, code, arg } => ("IntentRevealed", [&arena[..], &beat.to_le_bytes(), &[*slot, *code, *arg as u8]].concat()),
        ProgramEvent::BeatAdvanced { arena, beat, start_tick, deadline_slot, live_mask, auto_mask, intents, drop_cut } => {
            ("BeatAdvanced", [&arena[..], &beat.to_le_bytes(), &start_tick.to_le_bytes(), &deadline_slot.to_le_bytes(), &live_mask.to_le_bytes(), &auto_mask.to_le_bytes(), &intents.concat(), &[*drop_cut]].concat())
        }
        ProgramEvent::GateReached { arena, beat, tick } => ("GateReached", [&arena[..], &beat.to_le_bytes(), &tick.to_le_bytes()].concat()),
    };
    let mut out = disc(name).to_vec();
    out.append(&mut v);
    out
}

impl ProgramEvent {
    pub fn arena(&self) -> &[u8; 32] {
        match self {
            ProgramEvent::GatedStart { arena, .. }
            | ProgramEvent::IntentCommitted { arena, .. }
            | ProgramEvent::IntentRevealed { arena, .. }
            | ProgramEvent::BeatAdvanced { arena, .. }
            | ProgramEvent::GateReached { arena, .. } => arena,
        }
    }

    /// The gateway's [`ChainEvent`] for this program event of match `m`, landed in transaction `tx`. `GatedStart`
    /// maps to `None`: it carries no VRF seed (the bridge's create response does).
    pub fn to_chain_event(&self, m: MatchKeys, tx: TxRef) -> Option<ChainEvent> {
        if *self.arena() != m.arena {
            return None;
        }
        Some(match *self {
            ProgramEvent::GatedStart { .. } => return None,
            ProgramEvent::IntentCommitted { beat, slot, commit, .. } => ChainEvent::IntentCommitted { m, beat, slot, commit, tx },
            ProgramEvent::IntentRevealed { beat, slot, code, arg, .. } => ChainEvent::IntentRevealed { m, beat, slot, code, arg, tx },
            ProgramEvent::BeatAdvanced { beat, start_tick, deadline_slot, live_mask, auto_mask, intents, drop_cut, .. } => ChainEvent::BeatAdvanced { m, beat, start_tick, deadline_slot, live_mask, auto_mask, intents, drop_cut, tx },
            ProgramEvent::GateReached { beat, tick, .. } => ChainEvent::GateReached { m, beat, tick, deadline_slot: 0 },
        })
    }
}
