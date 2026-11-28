//! The gateway ↔ chain boundary (W2-0 freeze), shaped by `docs/arena/interfaces/program-gated.md` (v1.1 frozen, v1.2 P-fixes). The chain is the
//! authority (doc 17 §5); the gateway sends jobs and reads the result back. The real bridge is W4
//! (`tools/arena-bridge`, TS); W2d adds an HTTP/queue client implementing this trait. [`mock::MockChain`] implements
//! it in-process with the same rush-core path and the program's rules.
//!
//! Per beat `b` (program-gated.md §5): `commit` × elig seats (concurrent) → `reveal` × committed seats (concurrent;
//! the bridge coalesces them into transactions, bridge-api v1.2 §2.2) → `advance(b)` (needs the gate of beat `b − 1`)
//! → the chain cranks to the gate → `await_gate(b)` (exactly `Arena.beat == b + 1`) → compare the World bytes.

pub mod bridge;
pub mod events;
pub mod markets;
pub mod mock;
pub mod refbridge;
pub mod rpc;
pub mod wire;

pub use crate::commit::MatchKeys;
use rush_core::world::MAX_PLAYERS;

/// The core version clients must see in `WorldAcc.core_version` (program-gated.md §6); anything else is refused.
pub const CORE_VERSION: u16 = rush_core::VERSION as u16;

/// One agent seat of a create (bridge-api v1.2 §2.0): what `join_agent` needs for W3c settlement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeatSpec {
    pub slot: u8,
    /// The agent's Crown claim key (base58 on the wire). `None` until agent registration carries one (W3c).
    pub claim_key: Option<[u8; 32]>,
    /// 1–32 bytes of `[A-Za-z0-9_-]` (the seat id); `None` = none.
    pub callsign: Option<String>,
}

/// `callsign` rule of program-gated.md v1.2-W3c (`join_agent`): 1–32 bytes of `[A-Za-z0-9_-]`.
pub fn callsign_ok(c: &str) -> bool {
    (1..=32).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// What the gateway asks the bridge to create (`create_match` job: arena init, `set_gate(1, window)`,
/// `join_agent` × seats, VRF deal, `start_sim`).
#[derive(Clone, Debug, Default)]
pub struct MatchSpec {
    /// Agent seats (bit per slot).
    pub agent_mask: u16,
    /// Decision window (`set_gate` `window_ms`; 0 → 10,000).
    pub window_ms: u32,
    /// Mock / tests only: a fixed seed. The real chain uses its VRF deal and reports the seed.
    pub seed: Option<[u8; 32]>,
    /// `rounds: final_only` (see `sim::MatchSetup::final_alive`; needs a gated `start_final` from W3).
    pub final_alive: Option<u16>,
    /// bridge-api v1.2: one entry per agent seat (claim key + callsign for `join_agent`, W3c). May be empty (the
    /// bridge then joins every `agent_mask` seat without them).
    pub seats: Vec<SeatSpec>,
}

/// A landed transaction (base58 signature on the real chain; `mock:…` on the mock).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TxRef(pub String);

/// The chain's gate state (`Arena` tail §2.1 + `WorldAcc`).
#[derive(Clone, Debug, Default)]
pub struct ChainWorld {
    pub core_version: u16,
    /// `Arena.beat`: the beat open for decisions (the running / last run beat is `beat − 1`).
    pub beat: u32,
    pub gate_reached: bool,
    pub gate_tick: u32,
    /// Canonical World bytes (`WorldAcc` offset 208, length at 132).
    pub bytes: Vec<u8>,
    /// `cur_intents` of the running / last beat (AUTO = `[0, 0xFF]`).
    pub cur_intents: [[u8; 2]; MAX_PLAYERS],
    pub live_mask: u16,
    pub auto_mask: u16,
    pub elig_mask: u16,
    /// `Arena.drop_cut` (G-5): DropQueue purchases the running / last beat may ingest at its first tick.
    pub drop_cut: u8,
    /// The match's DropQueue purchases (kinds, in order), as the bridge read them.
    pub drops: Vec<u8>,
    /// `Arena.beat_deadline_slot`: end of the decision window of `beat` (v1.2 P4: extended at the gate to
    /// `max(deadline, gate slot + window_slots)`). 0 = unknown.
    pub deadline_slot: u64,
    /// The rollup slot this read was made at (`getMultipleAccounts` `context.slot`). 0 = unknown.
    pub slot: u64,
    /// `Arena.slot_ms` (account offset 1426): the rollup's slot length. 0 = unknown.
    pub slot_ms: u8,
    /// `Arena.over` (v1.2 P6, offset 1560): 0 running, 1 DONE, 2 a crank saw the Match Aborted.
    pub over: u8,
}

impl ChainWorld {
    /// What is left of `beat`'s decision window at this read, by the chain's own clock (review G4). `None` when the
    /// read did not carry the slots.
    pub fn window_left(&self) -> Option<std::time::Duration> {
        if self.slot == 0 || self.slot_ms == 0 || self.deadline_slot == 0 {
            return None;
        }
        Some(std::time::Duration::from_millis(self.deadline_slot.saturating_sub(self.slot) * self.slot_ms as u64))
    }
}

/// Program events (§8), forwarded by the bridge to `/internal/v1/chain-events`. `Aborted` and `Settled` have no
/// program event: the bridge builds them from the accounts (bridge-api v1.2 §4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChainEvent {
    GatedStart { m: MatchKeys, agent_mask: u16, core_version: u16, seed: [u8; 32] },
    IntentCommitted { m: MatchKeys, beat: u32, slot: u8, commit: [u8; 32], tx: TxRef },
    IntentRevealed { m: MatchKeys, beat: u32, slot: u8, code: u8, arg: i8, tx: TxRef },
    /// `deadline_slot` = the decision deadline of `beat + 1` **at advance** (v1.2: the gate may extend it; read the
    /// account for the current value).
    BeatAdvanced { m: MatchKeys, beat: u32, start_tick: u32, deadline_slot: u64, live_mask: u16, auto_mask: u16, intents: [[u8; 2]; MAX_PLAYERS], drop_cut: u8, tx: TxRef },
    /// `deadline_slot`: v1.2, the bridge's reading of `Arena.beat_deadline_slot` at the gate (the program event has
    /// no such field; 0 = not given). The account stays the authority.
    GateReached { m: MatchKeys, beat: u32, tick: u32, deadline_slot: u64 },
    /// The match was aborted (Match status Aborted, or `Arena.over == 2`, or the arena ABORTED): the gateway stops
    /// driving it. `tx` = the abort transaction when the bridge sent it, else empty.
    Aborted { m: MatchKeys, tx: TxRef },
    Settled { m: MatchKeys, champion: u8, tx: TxRef },
    /// bridge-api v1.3 (markets.md §9.3): econ `OPEN_MARKETS` landed for the match; the 5 Market accounts (k order) and
    /// the DropQueue (base58).
    MarketsOpened { m: MatchKeys, markets: Vec<String>, drop_queue: String, tx: TxRef },
    /// bridge-api v1.3: a Chaos Drop purchase seen in the DropQueue (`index` in the match's queue, `kind` 1..4,
    /// `by` = the buyer's wallet, base58; `tick` = World tick of the purchase; `beat_seen` = `Arena.beat` then).
    DropBought { m: MatchKeys, index: u8, kind: u8, by: String, tick: u32, beat_seen: Option<u32> },
    /// bridge-api v1.3: every market of the match settled and paid (`txs` = the settle signatures).
    MarketsSettled { m: MatchKeys, markets: Vec<markets::MarketSettled>, txs: Vec<String> },
    /// bridge-api v1.3 (W3c): the vault Crown of an agent champion was minted (`asset` = the Crown, `vault` = the
    /// ArenaVault PDA, `tx` = the mint transaction; empty when the finalize's Magic Action minted it).
    CrownToVault { m: MatchKeys, asset: String, vault: String, tx: TxRef },
    /// bridge-api v1.3: the econ accounts were committed through the fee vault (accepted, not shown).
    EconCommitted { m: MatchKeys, txs: Vec<String> },
}

/// `ArenaError` (§7, Anchor offset 6100), the live errors gated paths reuse (60xx), the bridge's `CommitMismatch`,
/// plus transport failures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChainError {
    GateOff,
    WrongBeat { expected: u32 },
    NotAgentSeat,
    SlotOut,
    AlreadyCommitted,
    CommitClosed,
    NoCommit,
    BadRevealHash,
    RevealNotOpen,
    AlreadyRevealed,
    GateNotReached,
    DecisionOpen,
    MatchOver,
    GateBadArg,
    /// v1.2: `advance_beat` without the DropQueue PDA (a bridge bug).
    BadDropQueue,
    /// Live-program errors the gated paths reuse (program-gated.md §7): session failures on commit, start / join.
    Unauthorized,
    InvalidSlot,
    SlotNotAlive,
    InvalidChampion,
    AlreadyJoined,
    BadArenaState,
    SessionInvalid,
    /// bridge-api v1.2 (CP-04): the seat's ring already holds a **different** commitment for this beat. Not a program
    /// error (the program says `AlreadyCommitted`; the bridge compares the record): someone else signed for the seat.
    /// The gateway first tries to recognise `existing` (the ring's commitment, when the bridge sends it) as its own
    /// from before a restart (bridge-api v1.2 §2.2); otherwise it aborts the match (P0).
    CommitMismatch { existing: Option<[u8; 32]> },
    /// The bridge refused the gateway's token (401 / 403): a configuration error, never retried, never a seat AUTO.
    BridgeAuth,
    UnknownMatch,
    /// Gateway side, never on the wire: the chain is already past the gate awaited (`Arena.beat` > `beat + 1`, e.g. a
    /// watchdog advance). A resync, not a P0 (review G3).
    Ahead { beat: u32 },
    /// RPC / bridge failure (retryable; a reveal that never lands = AUTO for that seat).
    Transport(String),
}

impl ChainError {
    /// The program's error code, when it is one.
    pub fn code(&self) -> Option<u32> {
        Some(match self {
            ChainError::GateOff => 6100,
            ChainError::WrongBeat { .. } => 6101,
            ChainError::NotAgentSeat => 6102,
            ChainError::SlotOut => 6103,
            ChainError::AlreadyCommitted => 6104,
            ChainError::CommitClosed => 6105,
            ChainError::NoCommit => 6106,
            ChainError::BadRevealHash => 6107,
            ChainError::RevealNotOpen => 6108,
            ChainError::AlreadyRevealed => 6109,
            ChainError::GateNotReached => 6110,
            ChainError::DecisionOpen => 6111,
            ChainError::MatchOver => 6112,
            ChainError::GateBadArg => 6113,
            ChainError::BadDropQueue => 6114,
            ChainError::Unauthorized => 6000,
            ChainError::InvalidSlot => 6005,
            ChainError::SlotNotAlive => 6006,
            ChainError::InvalidChampion => 6011,
            ChainError::AlreadyJoined => 6024,
            ChainError::BadArenaState => 6025,
            ChainError::SessionInvalid => 6027,
            _ => return None,
        })
    }
}

impl core::fmt::Display for ChainError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ChainError {}

pub type ChainResult<T> = Result<T, ChainError>;

#[async_trait::async_trait]
pub trait ChainBridge: Send + Sync {
    /// Creates and starts a gated match; returns when beat 0 is open (`GatedStart`).
    async fn create_match(&self, spec: &MatchSpec) -> ChainResult<MatchKeys>;
    async fn commit(&self, m: &MatchKeys, beat: u32, slot: u8, commitment: [u8; 32]) -> ChainResult<TxRef>;
    async fn reveal(&self, m: &MatchKeys, beat: u32, slot: u8, code: u8, arg: i8, salt: [u8; 16]) -> ChainResult<TxRef>;
    /// `advance_beat(beat)`: the beat starts running; the bridge cranks it to its gate.
    async fn advance(&self, m: &MatchKeys, beat: u32) -> ChainResult<TxRef>;
    /// Resolves once the decision window of `beat` has closed (`now_slot ≥ beat_deadline_slot`): after it a missing
    /// reveal is AUTO and `advance` is allowed (program-gated.md §5 watchdog).
    async fn await_deadline(&self, m: &MatchKeys, beat: u32) -> ChainResult<()>;
    /// Resolves once beat `beat` reached its gate (`GateReached`), with the chain state there.
    async fn await_gate(&self, m: &MatchKeys, beat: u32) -> ChainResult<ChainWorld>;
    async fn read_world(&self, m: &MatchKeys) -> ChainResult<ChainWorld>;
    /// `abort_match` + `abort_arena` in one transaction (program-gated.md v1.2 §5), then the bridge's abort
    /// procedure (markets refund, finalize). The gateway calls it on a P0 that it cannot recover from (a
    /// `CommitMismatch`). Idempotent; an already aborted match returns its first result.
    async fn abort(&self, m: &MatchKeys, reason: &str) -> ChainResult<TxRef>;
    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<ChainEvent>;
    /// frames.md v1.1 `market`: the match's Market accounts as the chain holds them now (k order; empty = not known:
    /// no markets opened, or no rollup reader). Read-only, best effort: the spectator odds only.
    async fn markets(&self, _m: &MatchKeys) -> ChainResult<Vec<markets::MarketView>> {
        Ok(Vec::new())
    }
    /// Whether [`ChainBridge::markets`] can know the match's Markets at all (a `MarketsOpened` was seen and they can
    /// be read). Cheap, never blocks: the driver skips the read otherwise.
    fn markets_known(&self, _m: &MatchKeys) -> bool {
        false
    }
}
