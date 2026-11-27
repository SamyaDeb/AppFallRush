//! One beat, gateway side (doc 17 §5, program-gated.md v1.1 / v1.2 §5–6, W2-D-01, 04, 05; bridge-api v1.2).
//!
//! program-gated.md **v1.1**: `elig_mask` = agent ∧ alive of the gate World (refreshed at every gate); a beat ends at
//! `beat_boundary` or at the tick the director reaches DONE. A narrower chain `elig_mask` than the one passed is
//! tolerated (`SlotOut` on commit = skip), so a v1 chain still works.
//!
//! 1. Validate each submitted intent against the gate World; missing / invalid = AUTO (W2-D-01).
//! 2. `commit` for every seat in the chain's `elig_mask` **concurrently** (AUTO is a valid intent, so reveals open
//!    early), then `reveal` each committed seat concurrently; the bridge coalesces them into transactions (CP-04,
//!    bridge-api v1.2 §2.2). A seat job that fails `CommitClosed`, `RevealNotOpen`, a session error or in transport is
//!    never a beat error: the seat waits for the deadline (a `RevealNotOpen` reveal is sent again after it) or plays
//!    AUTO. A `CommitMismatch` (another commitment in the seat's ring) is a P0: the match is aborted.
//! 3. `advance(beat)`. The chain fixes `cur_intents` there; the gateway reads them back (`read_world`) and the
//!    preview applies **the chain's values** (review G1), so its frames can go out at once (W2-D-05) while the bridge
//!    cranks the beat on chain. The gateway's own rule on its reveal results ([`Sim::gate`]) is only an assertion: a
//!    difference (a reveal that landed with its response lost) is logged, not a P0.
//! 4. `await_gate(beat)`: exactly `Arena.beat == beat + 1` (review G3), then compare core version 3, `cur_intents`,
//!    gate tick and the **raw World bytes** (review G5). A mismatch is a P0: the chain wins and the preview is
//!    reloaded from the chain bytes and intents. A chain already past that gate (a watchdog advanced the next beat)
//!    is [`Verify::Unverified`], not a P0: the next beat resumes from the chain and verifies both.
//!
//! **Resumable (review G2):** a failed attempt leaves the [`Sim`] as it was. Every attempt reads the chain first
//! (core version 3 is checked before anything is sent, G5) and, when the advance already landed (`beat + 1`), skips
//! commit / reveal / advance and goes straight to the preview from the chain's `cur_intents`. A chain more than one
//! beat ahead is [`BeatError::Behind`] (the driver resyncs from the chain World).
//!
//! **Restarts (H1):** the driver writes the beat's validated intents to the store before the commits go out
//! ([`validated`]), and a restarted gateway re-uses them, so a re-sent commit is the same commitment. Without that
//! record, a `CommitMismatch` whose ring commitment the bridge returns is matched against the whole `(code, arg)`
//! space with the seat's deterministic salt: a hit is the gateway's own commitment from before the restart.

use crate::chain::{ChainBridge, ChainError, ChainWorld, MatchKeys, CORE_VERSION};
use crate::commit::{self, SaltKey};
use crate::sim::{Sim, TickOut};
use futures_util::future::join_all;
use rush_core::bots::intent::Intent;
use rush_core::world::MAX_PLAYERS;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verify {
    Ok { hash: u64 },
    /// P0: preview and chain disagreed; the preview was reloaded from the chain.
    Mismatch { preview: u64, chain: u64, tick: u32, intents_differ: bool },
    /// Review G3: the chain was already past this beat's gate when read (`Arena.beat = chain_beat > beat + 1`:
    /// someone advanced the next beat after its deadline). Not a P0: the preview (from the chain's `cur_intents`) is
    /// kept and the next beat, resumed from the chain, verifies it transitively.
    Unverified { chain_beat: u32 },
}

#[derive(Clone, Debug)]
pub struct BeatReport {
    pub beat: u32,
    /// Ticks the beat ran (the preview; equal to the chain's unless a P0 fired).
    pub ticks: u32,
    pub start_tick: u32,
    /// `cur_intents` of the beat (what the chain applied).
    pub applied: [[u8; 2]; MAX_PLAYERS],
    pub live_mask: u16,
    /// Seats whose commit or reveal did not land (as far as the gateway saw).
    pub not_landed: Vec<u8>,
    /// The chain's `elig_mask` for the next beat (pass it to the next `run_beat`).
    pub next_elig: u16,
    pub verify: Verify,
    /// The beat's Chaos Drop cut and the purchases (G-5).
    pub drop_cut: u8,
    pub drops: Vec<u8>,
    /// G1 assertion: seats whose `cur_intents` on chain differ from what the gateway expected from its own reveal
    /// results (a reveal that landed with its response lost, or the reverse). Logged, not a P0: the preview used the
    /// chain's values. 0 when the advance had already landed before this attempt (nothing to compare).
    pub intents_assert: u16,
    /// The advance had already landed before this attempt (a resumed beat).
    pub resumed: bool,
    /// Review G4: when the next beat's decision window closes **on chain** (`beat_deadline_slot`, by the chain's slot
    /// clock at the gate read), as a local instant. `None` when the read carried no slots.
    pub next_close: Option<Instant>,
}

#[derive(Debug)]
pub enum BeatError {
    Chain(ChainError),
    /// The chain World has another core version (program-gated.md §6: refuse).
    CoreVersion(u16),
    BadChainBytes,
    /// The chain is more than one beat ahead of this beat (`Arena.beat = chain_beat`): the gateway lost the beats in
    /// between (no `cur_intents` for them). The driver resyncs from the chain World.
    Behind { chain_beat: u32 },
    /// CP-04: the seat's ring holds another commitment for this beat. Its key signed something the gateway did not:
    /// P0, the driver aborts the match.
    CommitMismatch { slot: u8 },
    /// The chain refuses decisions: `MatchOver` (DONE, or a crank saw the Match Aborted) or `GateOff` (arena
    /// aborted) before the preview reached DONE. `over` = 1 for MatchOver, 2 for an abort.
    Over { over: u8 },
    /// The bridge gave `cur_intents` the chain cannot have stored (not AUTO and not valid on the gate World, G-3).
    BadChainIntents { slot: u8 },
}
impl From<ChainError> for BeatError {
    fn from(e: ChainError) -> Self {
        match e {
            ChainError::CommitMismatch { .. } => BeatError::CommitMismatch { slot: u8::MAX },
            ChainError::MatchOver => BeatError::Over { over: 1 },
            ChainError::GateOff => BeatError::Over { over: 2 },
            e => BeatError::Chain(e),
        }
    }
}

/// Reads after an advance are retried this often while the read still shows the beat open (a lagging reader).
const READ_LAG_TRIES: u32 = 40;
const READ_LAG_EVERY: Duration = Duration::from_millis(150);

/// Runs beat `beat` of match `m` from the gate `sim` is at. `elig` = the chain's `elig_mask` for this beat
/// (`agent_mask` for beat 0, then the previous report's `next_elig`). `chosen[s]` = seat `s`'s submitted intent
/// (`None` = missing). `on_tick` sees every previewed tick (frames, events). On `Err` the `sim` is unchanged.
#[allow(clippy::too_many_arguments)]
pub async fn run_beat(bridge: &dyn ChainBridge, m: &MatchKeys, key: &SaltKey, sim: &mut Sim, agent_mask: u16, elig: u16, beat: u32, chosen: &[Option<Intent>; MAX_PLAYERS], on_tick: impl FnMut(&Sim, &TickOut)) -> Result<BeatReport, BeatError> {
    attempt(bridge, m, key, sim, agent_mask, elig, beat, chosen, false, on_tick).await
}

/// A retry of [`run_beat`] (review G2). Every attempt reads `Arena.beat` first, so this is [`run_beat`]: if the
/// advance already landed it previews from the chain's `cur_intents` and verifies, without sending commit / reveal /
/// advance again. Kept as a name for the driver's retries.
#[allow(clippy::too_many_arguments)]
pub async fn resume_beat(bridge: &dyn ChainBridge, m: &MatchKeys, key: &SaltKey, sim: &mut Sim, agent_mask: u16, elig: u16, beat: u32, chosen: &[Option<Intent>; MAX_PLAYERS], on_tick: impl FnMut(&Sim, &TickOut)) -> Result<BeatReport, BeatError> {
    attempt(bridge, m, key, sim, agent_mask, elig, beat, chosen, true, on_tick).await
}

#[allow(clippy::too_many_arguments)]
async fn attempt(bridge: &dyn ChainBridge, m: &MatchKeys, key: &SaltKey, sim: &mut Sim, agent_mask: u16, elig: u16, beat: u32, chosen: &[Option<Intent>; MAX_PLAYERS], resume: bool, on_tick: impl FnMut(&Sim, &TickOut)) -> Result<BeatReport, BeatError> {
    let _ = resume;
    let snap = sim.snapshot();
    let r = beat_inner(bridge, m, key, sim, agent_mask, elig, beat, chosen, on_tick).await;
    if r.is_err() {
        sim.restore(snap);
    }
    r
}

/// G5: refuse any core version but 3 (program-gated.md §6).
pub fn check_cv(cw: &ChainWorld) -> Result<(), BeatError> {
    if cw.core_version != CORE_VERSION {
        return Err(BeatError::CoreVersion(cw.core_version));
    }
    Ok(())
}

/// The intents a beat commits for the `elig` seats: each submitted intent validated against the gate World (invalid
/// or missing → AUTO, W2-D-01). The driver stores these before the commits go out (H1).
pub fn validated(sim: &Sim, elig: u16, chosen: &[Option<Intent>; MAX_PLAYERS]) -> [Intent; MAX_PLAYERS] {
    let mut rec = [Intent::AUTO; MAX_PLAYERS];
    for (s, r) in rec.iter_mut().enumerate() {
        if elig >> s & 1 == 1 {
            *r = chosen[s].map_or(Intent::AUTO, |i| sim.validate(s, i));
        }
    }
    rec
}

/// H1 recovery: the `(code, arg)` whose commitment with the seat's deterministic salt is `existing`, if any.
pub fn recover_intent(m: &MatchKeys, key: &SaltKey, slot: u8, beat: u32, existing: &[u8; 32]) -> Option<Intent> {
    let salt = key.salt(m, slot, beat);
    for code in 0..=255u8 {
        for arg in -128..=127i8 {
            if commit::commitment(m, slot, beat, [code, arg as u8], &salt) == *existing {
                return Some(Intent::new(code, arg));
            }
        }
    }
    None
}

fn seat_log(what: &str, beat: u32, slot: u8, e: &ChainError) {
    // one JSON line per refused seat job (the seat plays AUTO); never carries salts or keys
    eprintln!("{}", serde_json::json!({"level": "warn", "what": what, "beat": beat, "slot": slot, "error": e.to_string()}));
}

/// The local decision window of a beat (review G4): the configured `local` window, but never past the chain's own
/// deadline minus `margin` (time for the commits to land). Without chain slots: `local`.
pub fn decision_close(now: Instant, local: Duration, margin: Duration, chain_close: Option<Instant>) -> Instant {
    let l = now + local;
    match chain_close {
        Some(c) => l.min(c.checked_sub(margin).unwrap_or(now).max(now)),
        None => l,
    }
}

/// How the decision phase ended.
enum Decided {
    /// We sent the advance and it landed (`revealed` = the seats whose reveal landed, by the responses).
    Advanced { revealed: [Option<Intent>; MAX_PLAYERS] },
    /// A `WrongBeat { expected: beat + 1 }` on the way: the advance had already landed (ours with a lost response, or
    /// a watchdog's).
    AlreadyAdvanced,
}

fn wrong_beat(beat: u32, expected: u32) -> BeatError {
    if expected > beat + 1 {
        BeatError::Behind { chain_beat: expected }
    } else {
        BeatError::Chain(ChainError::WrongBeat { expected })
    }
}

#[allow(clippy::too_many_arguments)]
async fn decide(bridge: &dyn ChainBridge, m: &MatchKeys, key: &SaltKey, sim: &Sim, elig: u16, beat: u32, chosen: &[Option<Intent>; MAX_PLAYERS], not_landed: &mut Vec<u8>) -> Result<Decided, BeatError> {
    let seats: Vec<u8> = (0..MAX_PLAYERS as u8).filter(|s| elig >> s & 1 == 1).collect();
    let mut rec = validated(sim, elig, chosen);
    // commits, all seats at once (the bridge coalesces them: 5 per transaction with its fee payer)
    let res = join_all(seats.iter().map(|&s| {
        let c = commit::commitment(m, s, beat, rec[s as usize].to_bytes(), &key.salt(m, s, beat));
        async move { (s, bridge.commit(m, beat, s, c).await) }
    }))
    .await;
    let mut committed = Vec::new();
    for (s, r) in res {
        match r {
            Ok(_) => committed.push(s),
            // the seat plays AUTO (after the deadline): never a beat error (CP-04)
            Err(ChainError::Transport(_) | ChainError::CommitClosed) => not_landed.push(s),
            Err(e @ (ChainError::SessionInvalid | ChainError::Unauthorized)) => {
                seat_log("commit_refused", beat, s, &e);
                not_landed.push(s);
            }
            // the chain's elig_mask is narrower than ours (W3 refreshed it at the gate): that seat is out, skip it
            Err(ChainError::SlotOut) => {}
            Err(ChainError::CommitMismatch { existing }) => match existing.and_then(|c| recover_intent(m, key, s, beat, &c)) {
                // H1: our own commitment from before a restart (same salt): reveal that intent
                Some(i) => {
                    eprintln!("{}", serde_json::json!({"level": "warn", "what": "commit_recovered", "beat": beat, "slot": s}));
                    rec[s as usize] = i;
                    committed.push(s);
                }
                None => return Err(BeatError::CommitMismatch { slot: s }),
            },
            Err(ChainError::WrongBeat { expected }) if expected == beat + 1 => return Ok(Decided::AlreadyAdvanced),
            Err(ChainError::WrongBeat { expected }) => return Err(wrong_beat(beat, expected)),
            // `AlreadyCommitted` is not "ours" (CP-04): a v1.2 bridge answers 200 for the same commitment and
            // CommitMismatch for another; anything else is a beat error (the driver retries)
            Err(e) => return Err(e.into()),
        }
    }
    let mut revealed = [None; MAX_PLAYERS];
    let (mut not_open, done) = reveal_all(bridge, m, key, beat, &rec, &committed, &mut revealed, not_landed).await?;
    if let Some(d) = done {
        return Ok(d);
    }
    let mut waited = false;
    loop {
        match bridge.advance(m, beat).await {
            Ok(_) => break,
            Err(ChainError::DecisionOpen) if !waited => {
                // a live seat's reveal did not land (or reveals never opened: a seat's commit did not land). Wait for
                // the window to close, send the reveals that were refused RevealNotOpen again (they open at the
                // deadline), then advance: the rest play AUTO.
                bridge.await_deadline(m, beat).await?;
                waited = true;
                let again = std::mem::take(&mut not_open);
                let (mut still, done) = reveal_all(bridge, m, key, beat, &rec, &again, &mut revealed, not_landed).await?;
                if let Some(d) = done {
                    return Ok(d);
                }
                // still RevealNotOpen after the deadline: those seats play AUTO
                not_landed.append(&mut still);
            }
            Err(ChainError::WrongBeat { expected }) if expected == beat + 1 => return Ok(Decided::AlreadyAdvanced),
            Err(ChainError::WrongBeat { expected }) => return Err(wrong_beat(beat, expected)),
            Err(e) => return Err(e.into()),
        }
    }
    not_landed.append(&mut not_open);
    Ok(Decided::Advanced { revealed })
}

/// Reveals for `seats`, all at once. Returns the seats refused `RevealNotOpen` (to send again after the deadline) and
/// `Some(AlreadyAdvanced)` if the chain had already moved on.
#[allow(clippy::too_many_arguments)]
async fn reveal_all(bridge: &dyn ChainBridge, m: &MatchKeys, key: &SaltKey, beat: u32, rec: &[Intent; MAX_PLAYERS], seats: &[u8], revealed: &mut [Option<Intent>; MAX_PLAYERS], not_landed: &mut Vec<u8>) -> Result<(Vec<u8>, Option<Decided>), BeatError> {
    let res = join_all(seats.iter().map(|&s| {
        let i = rec[s as usize];
        let salt = key.salt(m, s, beat);
        async move { (s, bridge.reveal(m, beat, s, i.code, i.arg, salt).await) }
    }))
    .await;
    let mut not_open = Vec::new();
    for (s, r) in res {
        match r {
            Ok(_) | Err(ChainError::AlreadyRevealed) => revealed[s as usize] = Some(rec[s as usize]),
            Err(ChainError::RevealNotOpen) => not_open.push(s),
            Err(ChainError::Transport(_) | ChainError::NoCommit) => not_landed.push(s),
            // M3: a refused reveal is that seat playing AUTO (logged), never a beat error
            Err(e @ (ChainError::SessionInvalid | ChainError::Unauthorized | ChainError::BadRevealHash)) => {
                seat_log("reveal_refused", beat, s, &e);
                not_landed.push(s);
            }
            Err(ChainError::WrongBeat { expected }) if expected == beat + 1 => return Ok((not_open, Some(Decided::AlreadyAdvanced))),
            Err(ChainError::WrongBeat { expected }) => return Err(wrong_beat(beat, expected)),
            Err(e) => return Err(e.into()),
        }
    }
    Ok((not_open, None))
}

/// The chain state right after the advance of `beat` (`Arena.beat == beat + 1`), retried while a lagging reader
/// still shows the beat open.
async fn read_after_advance(bridge: &dyn ChainBridge, m: &MatchKeys, beat: u32) -> Result<ChainWorld, BeatError> {
    for i in 0..READ_LAG_TRIES {
        let cw = bridge.read_world(m).await?;
        check_cv(&cw)?;
        if cw.over == 2 {
            return Err(BeatError::Over { over: 2 });
        }
        // LOW: a World whose purchase list is shorter than the cut is a stale / partial read: never preview with fewer
        // drops than the chain ingests
        if cw.beat == beat + 1 && cw.drops.len() >= cw.drop_cut as usize {
            return Ok(cw);
        }
        if cw.beat > beat + 1 {
            // the next beat was advanced too: this beat's cur_intents are gone from the account
            return Err(BeatError::Behind { chain_beat: cw.beat });
        }
        if i + 1 < READ_LAG_TRIES {
            tokio::time::sleep(READ_LAG_EVERY).await;
        }
    }
    Err(BeatError::Chain(ChainError::Transport(format!("beat {beat}: the advance landed but the World still shows the beat open"))))
}

#[allow(clippy::too_many_arguments)]
async fn beat_inner(bridge: &dyn ChainBridge, m: &MatchKeys, key: &SaltKey, sim: &mut Sim, agent_mask: u16, elig: u16, beat: u32, chosen: &[Option<Intent>; MAX_PLAYERS], on_tick: impl FnMut(&Sim, &TickOut)) -> Result<BeatReport, BeatError> {
    let mut not_landed = Vec::new();
    let mut landed_before = false;
    {
        // every attempt reads the chain first: G5 before anything is sent, G2 resume
        let cw = bridge.read_world(m).await?;
        check_cv(&cw)?;
        if cw.over == 2 {
            return Err(BeatError::Over { over: 2 });
        }
        if cw.beat == beat + 1 {
            landed_before = true;
        } else if cw.beat > beat + 1 {
            return Err(BeatError::Behind { chain_beat: cw.beat });
        } else if cw.beat != beat {
            return Err(BeatError::Chain(ChainError::WrongBeat { expected: cw.beat }));
        }
    }
    let revealed = if landed_before {
        None
    } else {
        match decide(bridge, m, key, sim, elig, beat, chosen, &mut not_landed).await? {
            Decided::Advanced { revealed } => Some(revealed),
            Decided::AlreadyAdvanced => {
                landed_before = true;
                None
            }
        }
    };
    // G-5: the beat's Chaos Drop cut was fixed at advance; read it (and the purchases) before previewing
    let at_adv = read_after_advance(bridge, m, beat).await?;
    sim.drops = at_adv.drops.clone();
    sim.drop_cut = at_adv.drop_cut as usize;
    // G1: the preview applies what the chain stored at advance (`Arena.cur_intents`), never the gateway's own idea of
    // which reveals landed. Our rule on the gate World is only an assertion.
    let live = sim.live_mask(agent_mask);
    let cur = at_adv.cur_intents;
    // LOW: the chain stores only AUTO or an intent valid on the gate World (G-3); anything else is not the chain's
    for (s, r) in cur.iter().enumerate() {
        let i = Intent::from_bytes(*r);
        if !i.is_auto() && !rush_core::bots::intent::intent_valid(&sim.w, s, i) {
            return Err(BeatError::BadChainIntents { slot: s as u8 });
        }
    }
    let intents_assert = match &revealed {
        Some(rv) => {
            let (expect, _auto) = sim.gate(agent_mask, rv);
            (0..MAX_PLAYERS).filter(|&s| expect[s] != cur[s]).fold(0u16, |a, s| a | 1 << s)
        }
        None => 0,
    };
    let start_tick = sim.w.tick;
    sim.set_records(cur);
    // v1.1: the beat ends at beat_boundary or at the tick the director reaches DONE, on chain and here
    let ticks = sim.run_beat(on_tick);
    not_landed.sort_unstable();
    not_landed.dedup();
    let mut report = BeatReport {
        beat,
        ticks,
        start_tick,
        applied: cur,
        live_mask: live,
        not_landed,
        next_elig: sim.elig_mask(agent_mask),
        verify: Verify::Unverified { chain_beat: beat + 2 },
        drop_cut: sim.drop_cut as u8,
        drops: sim.drops.clone(),
        intents_assert,
        resumed: landed_before,
        next_close: None,
    };
    let cw = match bridge.await_gate(m, beat).await {
        Ok(cw) => cw,
        Err(ChainError::Ahead { beat: chain_beat }) => {
            // G3: a watchdog advanced the next beat before we read this gate. Not a P0; the next beat resumes.
            report.verify = Verify::Unverified { chain_beat };
            return Ok(report);
        }
        Err(e) => return Err(e.into()),
    };
    let read_at = Instant::now();
    check_cv(&cw)?;
    let preview_bytes = sim.to_bytes();
    let preview = sim.hash();
    let intents_differ = cw.cur_intents != cur;
    // G5: the raw canonical World bytes, not only their FNV-64
    let verify = if cw.bytes == preview_bytes && cw.gate_tick == sim.w.tick && !intents_differ {
        Verify::Ok { hash: preview }
    } else {
        let chain = rush_core::world::World::from_bytes(&cw.bytes).ok_or(BeatError::BadChainBytes)?.hash();
        sim.records = cw.cur_intents;
        if !sim.reload(&cw.bytes) {
            return Err(BeatError::BadChainBytes);
        }
        Verify::Mismatch { preview, chain, tick: cw.gate_tick, intents_differ }
    };
    report.applied = cw.cur_intents;
    report.next_elig = cw.elig_mask;
    report.verify = verify;
    report.next_close = cw.window_left().map(|d| read_at + d);
    Ok(report)
}
