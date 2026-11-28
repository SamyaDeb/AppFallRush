//! Reads the chain World straight from the rollup RPC by **polling** (doc 17 §8): `getMultipleAccounts` for the
//! `Arena` and `WorldAcc` accounts every 150 ms, one request in flight, `processed` commitment — the rule
//! `packages/chain/src/rollup.ts` adopted after the account subscription delivered ~1.2 complete ticks/s with gaps
//! to 2.7 s on devnet (FallRush `7d93788`). No `accountSubscribe` is used.
//!
//! Reading the World from the rollup itself, not through the bridge, keeps the P0 check independent of the bridge:
//! the bridge sends the jobs, the gateway verifies what the chain holds. Layout: program-gated.md v1.2 §2.1 (the
//! `ArenaGate` tail after the 1,432-byte `Arena`) and the live `WorldAcc` (`len` at 132, `core_version` at 142,
//! canonical World bytes at 208); W3's `gate.rs` field order checked against those offsets 2026-11-26.

use super::*;
use base64::Engine;
use serde_json::{json, Value};
use std::time::Duration;

/// Default poll period (rollup.ts `accountPollMs` on devnet since FallRush `7d93788`).
pub const POLL: Duration = Duration::from_millis(150);

pub mod off {
    //! Account offsets (8-byte Anchor discriminator included).
    pub const ARENA_LEN: usize = 1_624;
    /// `Arena.slot_ms` (u8) in the live 1,424-byte `Arena` struct (sim.rs): 8 disc + 1,384 of keys + 42.
    pub const SLOT_MS: usize = 1_426;
    /// v1.2 P6: `over` (u8) at the start of the old `_reserved`.
    pub const OVER: usize = 1_560;
    pub const GATE_REACHED: usize = 1_433;
    pub const AGENT_MASK: usize = 1_434;
    pub const BEAT: usize = 1_436;
    pub const GATE_TICK: usize = 1_440;
    pub const DEADLINE_SLOT: usize = 1_448;
    pub const ELIG: usize = 1_460;
    pub const LIVE: usize = 1_462;
    pub const AUTO: usize = 1_464;
    pub const DROP_CUT: usize = 1_466;
    pub const CUR_INTENTS: usize = 1_468;
    pub const WORLD_LEN: usize = 132;
    pub const CORE_VERSION: usize = 142;
    pub const WORLD_BYTES: usize = 208;
}

/// The two accounts of a match (base58).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accounts {
    pub arena: String,
    pub world: String,
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

/// Decodes the gate state and the World from raw account data. `drops` (the DropQueue purchases) is not in these
/// accounts: it stays empty here and comes from the bridge.
pub fn decode(arena: &[u8], world: &[u8]) -> Option<(ChainWorld, u64)> {
    if arena.len() < off::ARENA_LEN || world.len() < off::WORLD_BYTES {
        return None;
    }
    let n = u32_at(world, off::WORLD_LEN) as usize;
    let bytes = world.get(off::WORLD_BYTES..off::WORLD_BYTES + n)?.to_vec();
    let cur = core::array::from_fn(|s| [arena[off::CUR_INTENTS + 2 * s], arena[off::CUR_INTENTS + 2 * s + 1]]);
    let deadline = u64::from_le_bytes(arena[off::DEADLINE_SLOT..off::DEADLINE_SLOT + 8].try_into().unwrap());
    Some((
        ChainWorld {
            core_version: u16_at(world, off::CORE_VERSION),
            beat: u32_at(arena, off::BEAT),
            gate_reached: arena[off::GATE_REACHED] == 1,
            gate_tick: u32_at(arena, off::GATE_TICK),
            bytes,
            cur_intents: cur,
            live_mask: u16_at(arena, off::LIVE),
            auto_mask: u16_at(arena, off::AUTO),
            elig_mask: u16_at(arena, off::ELIG),
            drop_cut: arena[off::DROP_CUT],
            drops: Vec::new(),
            deadline_slot: deadline,
            slot: 0,
            slot_ms: arena[off::SLOT_MS],
            over: arena[off::OVER],
        },
        deadline,
    ))
}

/// The inverse of [`decode`] (the reference bridge's mock RPC; round-trip tested): account data in the v1.2 layout (v1.1 offsets + `slot_ms`, `over`).
pub fn encode(w: &ChainWorld, deadline_slot: u64) -> (Vec<u8>, Vec<u8>) {
    let mut a = vec![0u8; off::ARENA_LEN];
    a[off::GATE_REACHED] = w.gate_reached as u8;
    a[off::BEAT..off::BEAT + 4].copy_from_slice(&w.beat.to_le_bytes());
    a[off::GATE_TICK..off::GATE_TICK + 4].copy_from_slice(&w.gate_tick.to_le_bytes());
    a[off::DEADLINE_SLOT..off::DEADLINE_SLOT + 8].copy_from_slice(&deadline_slot.to_le_bytes());
    a[off::ELIG..off::ELIG + 2].copy_from_slice(&w.elig_mask.to_le_bytes());
    a[off::LIVE..off::LIVE + 2].copy_from_slice(&w.live_mask.to_le_bytes());
    a[off::AUTO..off::AUTO + 2].copy_from_slice(&w.auto_mask.to_le_bytes());
    a[off::DROP_CUT] = w.drop_cut;
    a[off::SLOT_MS] = w.slot_ms;
    a[off::OVER] = w.over;
    for (s, r) in w.cur_intents.iter().enumerate() {
        a[off::CUR_INTENTS + 2 * s] = r[0];
        a[off::CUR_INTENTS + 2 * s + 1] = r[1];
    }
    let mut wo = vec![0u8; 2_256];
    wo[off::WORLD_LEN..off::WORLD_LEN + 4].copy_from_slice(&(w.bytes.len() as u32).to_le_bytes());
    wo[off::CORE_VERSION..off::CORE_VERSION + 2].copy_from_slice(&w.core_version.to_le_bytes());
    wo[off::WORLD_BYTES..off::WORLD_BYTES + w.bytes.len()].copy_from_slice(&w.bytes);
    (a, wo)
}

pub struct RpcReader {
    url: String,
    c: reqwest::Client,
    pub every: Duration,
    pub total: Duration,
    /// Requests sent (tests / metrics).
    pub polls: std::sync::atomic::AtomicU64,
}

impl RpcReader {
    pub fn new(url: &str) -> RpcReader {
        RpcReader { url: url.to_string(), c: reqwest::Client::new(), every: POLL, total: Duration::from_secs(180), polls: Default::default() }
    }

    async fn rpc(&self, method: &str, params: Value) -> ChainResult<Value> {
        self.polls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let r = self.c.post(&self.url).timeout(Duration::from_secs(15)).json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).send().await.map_err(|_| ChainError::Transport(format!("rpc {method}: connect / timeout")))?;
        let v: Value = r.json().await.map_err(|_| ChainError::Transport(format!("rpc {method}: bad response")))?;
        if v.get("error").is_some_and(|e| !e.is_null()) {
            return Err(ChainError::Transport(format!("rpc {method}: {}", v["error"]["message"].as_str().unwrap_or("error"))));
        }
        Ok(v["result"].clone())
    }

    /// One consistent read of both accounts (same slot) → the chain state and the beat's deadline slot.
    pub async fn read(&self, a: &Accounts) -> ChainResult<(ChainWorld, u64)> {
        let r = self.rpc("getMultipleAccounts", json!([[a.arena, a.world], {"encoding": "base64", "commitment": "processed"}])).await?;
        let data = |i: usize| -> Option<Vec<u8>> { base64::engine::general_purpose::STANDARD.decode(r["value"][i]["data"][0].as_str()?).ok() };
        let slot = r["context"]["slot"].as_u64().unwrap_or(0);
        match (data(0), data(1)) {
            (Some(ar), Some(wo)) => decode(&ar, &wo).map(|(mut w, d)| {
                w.slot = slot;
                (w, d)
            }).ok_or_else(|| ChainError::Transport("rpc: accounts too short for the v1.2 layout".into())),
            _ => Err(ChainError::UnknownMatch),
        }
    }

    /// Raw data of several accounts (base58 keys) in one read; `None` for an account that does not exist.
    pub async fn accounts(&self, keys: &[String]) -> ChainResult<Vec<Option<Vec<u8>>>> {
        let r = self.rpc("getMultipleAccounts", json!([keys, {"encoding": "base64", "commitment": "processed"}])).await?;
        Ok((0..keys.len()).map(|i| base64::engine::general_purpose::STANDARD.decode(r["value"][i]["data"][0].as_str()?).ok()).collect())
    }

    pub async fn slot(&self) -> ChainResult<u64> {
        self.rpc("getSlot", json!([{"commitment": "processed"}])).await?.as_u64().ok_or_else(|| ChainError::Transport("rpc getSlot".into()))
    }

    /// Polls every `every` (one request in flight) until beat `beat` reached its gate: `Arena.beat == beat + 1` and
    /// `gate_reached` (review G3: exactly; further ahead is [`ChainError::Ahead`], a resync, not a P0).
    pub async fn await_gate(&self, a: &Accounts, beat: u32) -> ChainResult<ChainWorld> {
        let until = tokio::time::Instant::now() + self.total;
        loop {
            let t0 = tokio::time::Instant::now();
            match self.read(a).await {
                // M6: an aborted match ends the wait (the Aborted push may be lost)
                Ok((w, _)) if w.over == 2 => return Err(ChainError::GateOff),
                Ok((w, _)) if w.beat == beat + 1 && w.gate_reached => return Ok(w),
                Ok((w, _)) if w.beat > beat + 1 => return Err(ChainError::Ahead { beat: w.beat }),
                Ok(_) | Err(ChainError::Transport(_)) => {}
                Err(e) => return Err(e),
            }
            if t0 >= until {
                return Err(ChainError::Transport(format!("gate of beat {beat}: not reached in {} s", self.total.as_secs())));
            }
            tokio::time::sleep_until(t0 + self.every).await;
        }
    }

    /// Polls until the decision window of `beat` closed (`slot ≥ beat_deadline_slot`) or the beat moved on.
    pub async fn await_deadline(&self, a: &Accounts, beat: u32) -> ChainResult<()> {
        let until = tokio::time::Instant::now() + self.total;
        loop {
            let t0 = tokio::time::Instant::now();
            if let Ok((w, deadline)) = self.read(a).await {
                if w.beat != beat || self.slot().await.is_ok_and(|s| s >= deadline) {
                    return Ok(());
                }
            }
            if t0 >= until {
                return Err(ChainError::Transport(format!("deadline of beat {beat}: not reached")));
            }
            tokio::time::sleep_until(t0 + self.every).await;
        }
    }
}
