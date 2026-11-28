//! In-process mock of the gated `fall_rush_arena` program (program-gated.md v1.1 §4 + the v1.2-P rules the gateway sees:
//! `over` / `MatchOver`, the deadline extended at the gate) and of bridge-api v1.2 (commit idempotency /
//! `CommitMismatch`, `abort`), until W4's bridge exists.
//!
//! It keeps its own [`Sim`] and enforces the program's rules: commits only from `elig_mask` seats, once per beat, before
//! the deadline; reveals only once every elig seat committed (or after the deadline) and only if they open the
//! commitment; `advance_beat` only at a gate, with every live seat revealed (or after the deadline); validity at
//! advance against the gate World (G-3), missing / invalid = AUTO; the beat then runs to the next `beat_boundary`
//! (G-1) or at DONE, and the gate refreshes `elig_mask` (v1.1). Here the cranking happens inside `advance`, so a beat
//! is at its gate when `advance` returns.
//!
//! Faults for tests: reveals that never land, a chain World that diverges, expired deadlines, latency.

use super::*;
use crate::commit;
use crate::sim::{MapSet, MatchSetup, Sim};
use rush_core::bots::intent::Intent;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast;

#[derive(Default)]
pub struct Faults {
    /// frames.md v1.1: every `markets` read takes this long (a slow rollup RPC).
    pub markets_latency: Option<Duration>,
    /// `(beat, slot)` reveals that fail in transport (the seat plays AUTO that beat).
    pub fail_reveal: HashSet<(u32, u8)>,
    /// `(beat, slot)` reveals that **land** but whose response is lost (the caller sees a transport error; the chain
    /// applies the intent). Review G1.
    pub lose_reveal_response: HashSet<(u32, u8)>,
    /// After these beats run, the chain World diverges from any preview (player 0 nudged 7 mm).
    pub diverge_after: HashSet<u32>,
    /// Beats whose decision window has expired (advance without reveals is allowed; commits are closed). The mock's
    /// `await_deadline` adds the beat here.
    pub expired: HashSet<u32>,
    /// Added to every call.
    pub latency: Option<Duration>,
    /// `(beat, slot)` commits that fail in transport (never land).
    pub fail_commit: HashSet<(u32, u8)>,
    /// `(beat, slot)`: someone else already committed **another** commitment for the seat (a compromised key): the
    /// gateway's commit then fails `CommitMismatch`.
    pub foreign_commit: HashSet<(u32, u8)>,
    /// `(beat, slot)` reveals refused with this program error (no state change).
    pub refuse_reveal: HashMap<(u32, u8), ChainError>,
    /// Added before every `create_match` (a slow create, as the bridge's VRF deal + delegation; C1 lobby gap).
    pub create_delay: Option<Duration>,
    /// Added before every `advance` (a slow advance: a window to kill the gateway between commit and advance).
    pub advance_delay: Option<Duration>,
    /// Every World read reports a `cur_intents` the chain cannot hold (slot 0 = code 250).
    pub corrupt_cur_intents: bool,
    /// The next N World reads drop the last DropQueue purchase (a partial read).
    pub short_drops_reads: u32,
    /// Report this core version instead of 3 (GatedStart and every World read).
    pub core_version: Option<u16>,
    /// Beats whose `advance` **lands** but whose response is lost (review G2: the caller retries a landed advance).
    pub lose_advance_response: HashSet<u32>,
    /// Review G3: when the gateway first asks for the gate of one of these beats, a watchdog (anyone) has already
    /// advanced the next beat after its deadline (every live seat AUTO) and cranked it to its gate.
    pub watchdog_at_gate: HashSet<u32>,
    /// Review G2: the gate of these beats is never seen (the read times out: a stuck crank, C1).
    pub stuck_gate: HashSet<u32>,
    /// Review G4: rollup slots the crank of these beats takes (a slow gate). The mock's slot clock jumps by that much.
    pub crank_slots: std::collections::HashMap<u32, u64>,
    /// Like `crank_slots`, for every beat.
    pub crank_slots_all: u64,
    /// v1.1's deadline rule (set at advance only) instead of v1.2 P4's (extended at the gate to
    /// `max(deadline, now + window_slots)`).
    pub v11_deadline: bool,
    /// v1's `elig_mask` rule (refreshed at `advance` from the World where the beat starts, so one beat stale) instead
    /// of v1.1's (agent ∧ alive of the gate World, refreshed at every gate). The driver tolerates both.
    pub w3_v1_stale_elig: bool,
}

#[derive(Clone)]
struct Rec {
    commit: [u8; 32],
    revealed: Option<Intent>,
    tx: TxRef,
}

struct MatchState {
    sim: Sim,
    agent_mask: u16,
    beat: u32,
    gate_reached: bool,
    gate_tick: u32,
    elig: u16,
    live: u16,
    auto: u16,
    cur: [[u8; 2]; MAX_PLAYERS],
    recs: [Option<Rec>; MAX_PLAYERS],
    settled: bool,
    drops: Vec<u8>,
    drop_cut: u8,
    window_slots: u64,
    deadline_slot: u64,
    /// v1.2 P6 `over`; 3 here = the arena was aborted (`abort_arena`: decisions fail `GateOff`).
    over: u8,
}

impl MatchState {
    /// v1.2 P6: commit / reveal / advance after DONE or an abort.
    fn decisions_open(&self) -> ChainResult<()> {
        match self.over {
            3 => Err(ChainError::GateOff),
            0 if !self.sim.done() => Ok(()),
            _ => Err(ChainError::MatchOver),
        }
    }
    fn commit_mask(&self) -> u16 {
        (0..MAX_PLAYERS).filter(|&s| self.recs[s].is_some()).fold(0, |m, s| m | 1 << s)
    }
    fn reveal_mask(&self) -> u16 {
        (0..MAX_PLAYERS).filter(|&s| self.recs[s].as_ref().is_some_and(|r| r.revealed.is_some())).fold(0, |m, s| m | 1 << s)
    }
    fn view(&self, slot: u64, slot_ms: u8, core_version: u16) -> ChainWorld {
        ChainWorld {
            core_version,
            deadline_slot: self.deadline_slot,
            slot,
            slot_ms,
            over: self.over.min(2),
            beat: self.beat,
            gate_reached: self.gate_reached,
            gate_tick: self.gate_tick,
            bytes: self.sim.to_bytes(),
            cur_intents: self.cur,
            live_mask: self.live,
            auto_mask: self.auto,
            elig_mask: self.elig,
            drop_cut: self.drop_cut,
            drops: self.drops.clone(),
        }
    }
}

pub struct MockChain {
    maps: Arc<MapSet>,
    matches: Mutex<HashMap<MatchKeys, MatchState>>,
    next: Mutex<u64>,
    tx_seq: Mutex<u64>,
    pub faults: Mutex<Faults>,
    events: broadcast::Sender<ChainEvent>,
    /// The mock rollup clock: slots since creation (`slot_ms` each) plus the slow-crank jumps.
    t0: std::time::Instant,
    pub slot_ms: u8,
    /// Calls per job kind (`commit`, `reveal`, `advance`, `read_world`, …): tests check what was (not) sent.
    pub calls: Mutex<HashMap<&'static str, u32>>,
    /// Tests: every accepted create's spec, in order (what the bridge would be asked to join).
    pub created: Mutex<Vec<MatchSpec>>,
    extra_slots: Mutex<u64>,
    /// frames.md v1.1: the crowd markets of each match (tests place bets with [`MockChain::place_bet`]).
    markets: Mutex<HashMap<MatchKeys, Vec<super::markets::MarketView>>>,
}

impl MockChain {
    pub fn new(maps: Arc<MapSet>) -> MockChain {
        let (events, _) = broadcast::channel(8192);
        MockChain { maps, matches: Mutex::new(HashMap::new()), next: Mutex::new(0), tx_seq: Mutex::new(0), faults: Mutex::new(Faults::default()), events, t0: std::time::Instant::now(), slot_ms: 50, extra_slots: Mutex::new(0), calls: Default::default(), created: Default::default(), markets: Default::default() }
    }

    fn tx(&self, what: &str) -> TxRef {
        let mut s = self.tx_seq.lock().unwrap();
        *s += 1;
        TxRef(format!("mock:{what}:{}", *s))
    }

    fn count(&self, what: &'static str) {
        *self.calls.lock().unwrap().entry(what).or_insert(0) += 1;
    }
    /// Calls of one kind so far.
    pub fn called(&self, what: &str) -> u32 {
        self.calls.lock().unwrap().get(what).copied().unwrap_or(0)
    }
    /// Tests: an event as a bridge would push it, with no chain state change (e.g. an `Aborted` the chain does not
    /// show yet).
    pub fn push_event(&self, e: ChainEvent) {
        self.emit(e);
    }

    async fn delay(&self) {
        let d = self.faults.lock().unwrap().latency;
        if let Some(d) = d {
            tokio::time::sleep(d).await;
        }
    }

    fn emit(&self, e: ChainEvent) {
        let _ = self.events.send(e);
    }

    /// A Chaos Drop purchase landing in the match's DropQueue (the crowd buys on `/live`; not a gateway call).
    pub fn buy_drop(&self, m: &MatchKeys, kind: u8) -> ChainResult<()> {
        self.buy_drop_by(m, kind, "mock-buyer")
    }

    /// [`MockChain::buy_drop`] by a named wallet; reports the purchase as the bridge does (`DropBought`, v1.3).
    pub fn buy_drop_by(&self, m: &MatchKeys, kind: u8, by: &str) -> ChainResult<()> {
        let (index, tick, beat) = {
            let mut g = self.matches.lock().unwrap();
            let st = g.get_mut(m).ok_or(ChainError::UnknownMatch)?;
            st.drops.push(kind);
            (st.drops.len() as u8 - 1, st.sim.w.tick, st.beat)
        };
        self.emit(ChainEvent::DropBought { m: *m, index, kind, by: by.to_string(), tick, beat_seen: Some(beat) });
        Ok(())
    }

    /// A crowd bet (devnet chips): `amount` on slot `outcome` of Market `k` (0 Champion, 1 FinalWinner, 2..4
    /// Qualify). The mock opens the 5 markets on first use; no windows, no balances (the program's rules are tested in
    /// the bridge, `tools/arena-bridge/test/markets.test.ts`).
    pub fn place_bet(&self, m: &MatchKeys, k: u8, outcome: usize, amount: u64) {
        use super::markets::{kind, status, MarketView};
        let mut g = self.markets.lock().unwrap();
        let v = g.entry(*m).or_insert_with(|| {
            (0..5u8).map(|k| MarketView { k, match_account: m.match_, kind: [kind::CHAMPION, kind::FINAL_WINNER, kind::QUALIFY, kind::QUALIFY, kind::QUALIFY][k as usize], round: if k >= 2 { k - 1 } else { 4 }, status: status::OPEN, ..Default::default() }).collect()
        });
        let mk = &mut v[k as usize];
        mk.pool += amount;
        mk.stake[outcome] += amount;
        mk.n_bets = mk.n_bets.saturating_add(1);
    }

    fn cv(&self) -> u16 {
        self.faults.lock().unwrap().core_version.unwrap_or(CORE_VERSION)
    }

    /// The World as a read reports it (faults applied).
    fn shown(&self, mut w: ChainWorld) -> ChainWorld {
        let mut f = self.faults.lock().unwrap();
        if f.corrupt_cur_intents {
            w.cur_intents[0] = [250, 0];
        }
        if f.short_drops_reads > 0 && !w.drops.is_empty() {
            f.short_drops_reads -= 1;
            w.drops.pop();
        }
        w
    }

    /// Tests: the chain World changes under the gateway (player 0 nudged 7 mm), now.
    pub fn nudge(&self, m: &MatchKeys) {
        if let Some(st) = self.matches.lock().unwrap().get_mut(m) {
            st.sim.w.players[0].m.pos.x += 7;
        }
    }

    /// The mock rollup's current slot (1 at creation).
    pub fn now_slot(&self) -> u64 {
        1 + self.t0.elapsed().as_millis() as u64 / self.slot_ms.max(1) as u64 + *self.extra_slots.lock().unwrap()
    }

    fn expired(&self, beat: u32) -> bool {
        self.faults.lock().unwrap().expired.contains(&beat)
    }
}

fn h32(tag: &[u8], n: u64) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest([tag, &n.to_le_bytes()].concat()).into()
}

#[async_trait::async_trait]
impl ChainBridge for MockChain {
    async fn create_match(&self, spec: &MatchSpec) -> ChainResult<MatchKeys> {
        self.delay().await;
        let slow = self.faults.lock().unwrap().create_delay;
        if let Some(d) = slow {
            tokio::time::sleep(d).await;
        }
        if spec.agent_mask == 0 || spec.agent_mask >> MAX_PLAYERS != 0 {
            return Err(ChainError::GateBadArg);
        }
        // bridge-api v1.2 §2.0: seats inside agent_mask, callsigns 1–32 of [A-Za-z0-9_-]
        if spec.seats.iter().any(|x| x.slot as usize >= MAX_PLAYERS || spec.agent_mask >> x.slot & 1 == 0 || x.callsign.as_deref().is_some_and(|c| !callsign_ok(c)) || (x.claim_key.is_some() && x.callsign.is_none())) {
            return Err(ChainError::GateBadArg);
        }
        // bridge-api v1.2: final_alive → start_final(slots: [u8; 3]) = the 3 set bits ascending; anything else is
        // the program's InvalidChampion (not 3 distinct slots) / SlotNotAlive (a slot ≥ 12)
        if let Some(fa) = spec.final_alive {
            if fa >> MAX_PLAYERS != 0 {
                return Err(ChainError::SlotNotAlive);
            }
            if fa.count_ones() != 3 {
                return Err(ChainError::InvalidChampion);
            }
        }
        let n = {
            let mut g = self.next.lock().unwrap();
            *g += 1;
            *g
        };
        let m = MatchKeys { arena: h32(b"mock-arena", n), match_: h32(b"mock-match", n) };
        self.created.lock().unwrap().push(spec.clone());
        let seed = spec.seed.unwrap_or_else(|| h32(b"mock-vrf", n));
        let sim = Sim::new_match(self.maps.clone(), MatchSetup { seed, agent_mask: spec.agent_mask, final_alive: spec.final_alive });
        let window_ms = if spec.window_ms == 0 { 10_000 } else { spec.window_ms } as u64;
        let window_slots = window_ms.div_ceil(self.slot_ms.max(1) as u64).max(1);
        let st = MatchState {
            window_slots,
            deadline_slot: self.now_slot() + window_slots,
            over: 0,
            gate_tick: sim.w.tick,
            sim,
            agent_mask: spec.agent_mask,
            beat: 0,
            gate_reached: true,
            elig: spec.agent_mask,
            live: 0,
            auto: 0,
            cur: [Intent::AUTO.to_bytes(); MAX_PLAYERS],
            recs: Default::default(),
            settled: false,
            drops: Vec::new(),
            drop_cut: 0,
        };
        self.matches.lock().unwrap().insert(m, st);
        let cv = self.faults.lock().unwrap().core_version.unwrap_or(CORE_VERSION);
        self.emit(ChainEvent::GatedStart { m, agent_mask: spec.agent_mask, core_version: cv, seed });
        Ok(m)
    }

    async fn commit(&self, m: &MatchKeys, beat: u32, slot: u8, c: [u8; 32]) -> ChainResult<TxRef> {
        self.count("commit");
        self.delay().await;
        let (fail, foreign) = {
            let mut f = self.faults.lock().unwrap();
            (f.fail_commit.contains(&(beat, slot)), f.foreign_commit.remove(&(beat, slot)))
        };
        if fail {
            return Err(ChainError::Transport("injected: commit did not land".into()));
        }
        if foreign {
            let mut g = self.matches.lock().unwrap();
            if let Some(st) = g.get_mut(m) {
                if (slot as usize) < MAX_PLAYERS && st.beat == beat {
                    st.recs[slot as usize] = Some(Rec { commit: [0xEE; 32], revealed: None, tx: TxRef("foreign".into()) });
                }
            }
        }
        let expired = self.expired(beat);
        {
            let mut g = self.matches.lock().unwrap();
            let st = g.get_mut(m).ok_or(ChainError::UnknownMatch)?;
            st.decisions_open()?;
            if beat != st.beat {
                return Err(ChainError::WrongBeat { expected: st.beat });
            }
            if (slot as usize) >= MAX_PLAYERS || st.elig >> slot & 1 == 0 {
                return Err(ChainError::SlotOut);
            }
            if let Some(r) = &st.recs[slot as usize] {
                // bridge-api v1.2 (CP-04): the same commitment again is the first result (idempotent); a different
                // one is CommitMismatch (the program says AlreadyCommitted; the bridge compares the ring record)
                return if r.commit == c { Ok(r.tx.clone()) } else { Err(ChainError::CommitMismatch { existing: Some(r.commit) }) };
            }
            if expired {
                return Err(ChainError::CommitClosed);
            }
        }
        let tx = self.tx("commit");
        {
            let mut g = self.matches.lock().unwrap();
            let st = g.get_mut(m).ok_or(ChainError::UnknownMatch)?;
            st.recs[slot as usize] = Some(Rec { commit: c, revealed: None, tx: tx.clone() });
        }
        self.emit(ChainEvent::IntentCommitted { m: *m, beat, slot, commit: c, tx: tx.clone() });
        Ok(tx)
    }

    async fn reveal(&self, m: &MatchKeys, beat: u32, slot: u8, code: u8, arg: i8, salt: [u8; 16]) -> ChainResult<TxRef> {
        self.count("reveal");
        self.delay().await;
        if self.faults.lock().unwrap().fail_reveal.contains(&(beat, slot)) {
            return Err(ChainError::Transport("injected: reveal did not land".into()));
        }
        if let Some(e) = self.faults.lock().unwrap().refuse_reveal.get(&(beat, slot)).cloned() {
            return Err(e);
        }
        let expired = self.expired(beat);
        {
            let mut g = self.matches.lock().unwrap();
            let st = g.get_mut(m).ok_or(ChainError::UnknownMatch)?;
            st.decisions_open()?;
            if beat != st.beat {
                return Err(ChainError::WrongBeat { expected: st.beat });
            }
            let (elig, cm) = (st.elig, st.commit_mask());
            let r = st.recs.get_mut(slot as usize).and_then(|r| r.as_mut()).ok_or(ChainError::NoCommit)?;
            if r.revealed.is_some() {
                return Err(ChainError::AlreadyRevealed);
            }
            if cm & elig != elig && !expired {
                return Err(ChainError::RevealNotOpen);
            }
            if !commit::opens(&r.commit, m, slot, beat, [code, arg as u8], &salt) {
                return Err(ChainError::BadRevealHash);
            }
            r.revealed = Some(Intent::new(code, arg)); // validity is checked at advance (G-3)
        }
        let tx = self.tx("reveal");
        self.emit(ChainEvent::IntentRevealed { m: *m, beat, slot, code, arg, tx: tx.clone() });
        if self.faults.lock().unwrap().lose_reveal_response.remove(&(beat, slot)) {
            return Err(ChainError::Transport("injected: reveal landed, response lost".into()));
        }
        Ok(tx)
    }

    async fn advance(&self, m: &MatchKeys, beat: u32) -> ChainResult<TxRef> {
        self.count("advance");
        self.delay().await;
        let slow = self.faults.lock().unwrap().advance_delay;
        if let Some(d) = slow {
            tokio::time::sleep(d).await;
        }
        let expired = self.expired(beat);
        let (diverge, v1_elig, crank, v11_deadline) = {
            let f = self.faults.lock().unwrap();
            (f.diverge_after.contains(&beat), f.w3_v1_stale_elig, f.crank_slots.get(&beat).copied().unwrap_or(f.crank_slots_all), f.v11_deadline)
        };
        let now = self.now_slot();
        let tx = self.tx("advance");
        let (adv, gate, settled) = {
            let mut g = self.matches.lock().unwrap();
            let st = g.get_mut(m).ok_or(ChainError::UnknownMatch)?;
            if beat != st.beat {
                return Err(ChainError::WrongBeat { expected: st.beat });
            }
            if st.over == 3 {
                return Err(ChainError::GateOff);
            }
            if !st.gate_reached {
                return Err(ChainError::GateNotReached);
            }
            st.decisions_open()?;
            let live = st.sim.live_mask(st.agent_mask);
            if live & st.reveal_mask() != live && !expired {
                return Err(ChainError::DecisionOpen);
            }
            let revealed: [Option<Intent>; MAX_PLAYERS] = core::array::from_fn(|s| st.recs[s].as_ref().and_then(|r| r.revealed));
            let (cur, auto) = st.sim.gate(st.agent_mask, &revealed);
            st.cur = cur;
            st.live = live;
            st.auto = auto;
            st.elig = st.sim.elig_mask(st.agent_mask);
            st.beat += 1;
            st.recs = Default::default();
            st.gate_reached = false;
            st.deadline_slot = now + st.window_slots;
            let start_tick = st.sim.w.tick;
            st.drop_cut = st.drops.len().min(255) as u8;
            let adv = ChainEvent::BeatAdvanced { m: *m, beat, start_tick, deadline_slot: st.deadline_slot, live_mask: live, auto_mask: auto, intents: cur, drop_cut: st.drop_cut, tx: tx.clone() };
            // the bridge's cranks, to the gate
            st.sim.drops = st.drops.clone();
            st.sim.drop_cut = st.drop_cut as usize;
            st.sim.set_records(cur);
            // v1.1: the beat ends at beat_boundary or DONE; the gate refreshes elig_mask = agent ∧ alive
            st.sim.run_beat(|_, _| {});
            if !v1_elig {
                st.elig = st.sim.elig_mask(st.agent_mask);
            }
            if diverge {
                st.sim.w.players[0].m.pos.x += 7;
            }
            // the crank's slots (a slow gate, G4), then v1.2 P4: the window of the opened beat starts at the gate
            *self.extra_slots.lock().unwrap() += crank;
            let at_gate = self.now_slot();
            if !v11_deadline {
                st.deadline_slot = st.deadline_slot.max(at_gate + st.window_slots);
            }
            if st.sim.done() {
                st.over = 1;
            }
            st.gate_reached = true;
            st.gate_tick = st.sim.w.tick;
            let gate = ChainEvent::GateReached { m: *m, beat, tick: st.gate_tick, deadline_slot: st.deadline_slot };
            let settle = if st.sim.done() && !st.settled {
                st.settled = true;
                Some(st.sim.w.dir.champion)
            } else {
                None
            };
            (adv, gate, settle)
        };
        self.emit(adv);
        self.emit(gate);
        if let Some(champion) = settled {
            let t = self.tx("settle");
            self.emit(ChainEvent::Settled { m: *m, champion, tx: t });
        }
        if self.faults.lock().unwrap().lose_advance_response.remove(&beat) {
            return Err(ChainError::Transport("injected: advance landed, response lost".into()));
        }
        Ok(tx)
    }

    async fn await_deadline(&self, m: &MatchKeys, beat: u32) -> ChainResult<()> {
        self.delay().await;
        if !self.matches.lock().unwrap().contains_key(m) {
            return Err(ChainError::UnknownMatch);
        }
        self.faults.lock().unwrap().expired.insert(beat);
        Ok(())
    }

    async fn await_gate(&self, m: &MatchKeys, beat: u32) -> ChainResult<ChainWorld> {
        self.delay().await;
        if self.faults.lock().unwrap().watchdog_at_gate.remove(&beat) {
            // someone else's advance of the next beat after its deadline: every live seat AUTO
            self.faults.lock().unwrap().expired.insert(beat + 1);
            self.advance(m, beat + 1).await?;
        }
        if self.faults.lock().unwrap().stuck_gate.contains(&beat) {
            return Err(ChainError::Transport(format!("injected: gate of beat {beat} not reached in time")));
        }
        let slot = self.now_slot();
        let g = self.matches.lock().unwrap();
        let st = g.get(m).ok_or(ChainError::UnknownMatch)?;
        if st.over >= 2 {
            return Err(ChainError::GateOff);
        }
        // review G3: exactly beat + 1
        if st.beat > beat + 1 {
            Err(ChainError::Ahead { beat: st.beat })
        } else if st.beat == beat + 1 && st.gate_reached {
            let v = st.view(slot, self.slot_ms, self.cv());
            drop(g);
            Ok(self.shown(v))
        } else {
            Err(ChainError::GateNotReached)
        }
    }

    async fn read_world(&self, m: &MatchKeys) -> ChainResult<ChainWorld> {
        self.delay().await;
        let slot = self.now_slot();
        let g = self.matches.lock().unwrap();
        let v = g.get(m).ok_or(ChainError::UnknownMatch)?.view(slot, self.slot_ms, self.cv());
        drop(g);
        Ok(self.shown(v))
    }

    async fn abort(&self, m: &MatchKeys, _reason: &str) -> ChainResult<TxRef> {
        self.count("abort");
        self.delay().await;
        {
            let mut g = self.matches.lock().unwrap();
            let st = g.get_mut(m).ok_or(ChainError::UnknownMatch)?;
            if st.over == 3 {
                return Ok(TxRef("mock:abort:again".into()));
            }
            st.over = 3;
        }
        let tx = self.tx("abort");
        self.emit(ChainEvent::Aborted { m: *m, tx: tx.clone() });
        Ok(tx)
    }

    fn subscribe(&self) -> broadcast::Receiver<ChainEvent> {
        self.events.subscribe()
    }

    fn markets_known(&self, m: &MatchKeys) -> bool {
        self.markets.lock().unwrap().contains_key(m)
    }

    async fn markets(&self, m: &MatchKeys) -> ChainResult<Vec<super::markets::MarketView>> {
        self.count("markets");
        let d = self.faults.lock().unwrap().markets_latency;
        if let Some(d) = d {
            tokio::time::sleep(d).await;
        }
        Ok(self.markets.lock().unwrap().get(m).cloned().unwrap_or_default())
    }
}
