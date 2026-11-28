//! JSON wire format of the gateway ↔ bridge contract (`schema/bridge-api.md`). Pubkeys base58, 32-byte values and
//! salts hex, World bytes base64, intents as 24 hex bytes (12 × [code, arg]).

use super::*;
use crate::auth::{bs58, bs58_decode};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub fn key32(s: &str) -> Option<[u8; 32]> {
    bs58_decode(s)?.try_into().ok()
}
pub fn hex32(s: &str) -> Option<[u8; 32]> {
    hex::decode(s).ok()?.try_into().ok()
}
pub fn intents_hex(v: &[[u8; 2]; MAX_PLAYERS]) -> String {
    hex::encode(v.concat())
}
pub fn intents_of(s: &str) -> Option<[[u8; 2]; MAX_PLAYERS]> {
    let b = hex::decode(s).ok()?;
    (b.len() == 2 * MAX_PLAYERS).then(|| core::array::from_fn(|i| [b[2 * i], b[2 * i + 1]]))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct WireMatch {
    pub arena: String,
    #[serde(rename = "match")]
    pub match_: String,
}

impl WireMatch {
    pub fn of(m: &MatchKeys) -> WireMatch {
        WireMatch { arena: bs58(&m.arena), match_: bs58(&m.match_) }
    }
    pub fn keys(&self) -> Option<MatchKeys> {
        Some(MatchKeys { arena: key32(&self.arena)?, match_: key32(&self.match_)? })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct WireWorld {
    pub core_version: u16,
    pub beat: u32,
    pub gate_reached: bool,
    pub gate_tick: u32,
    pub world_b64: String,
    pub cur_intents: String,
    pub live_mask: u16,
    pub auto_mask: u16,
    pub elig_mask: u16,
    #[serde(default)]
    pub drop_cut: u8,
    #[serde(default)]
    pub drops: String,
    /// The `WorldAcc` address (base58), so the gateway can read the World from the rollup itself.
    #[serde(default)]
    pub world_account: Option<String>,
    /// v1.2: `Arena.beat_deadline_slot`, the slot of this read, `Arena.slot_ms`, `Arena.over` (0 = unknown / running).
    #[serde(default)]
    pub deadline_slot: u64,
    #[serde(default)]
    pub slot: u64,
    #[serde(default)]
    pub slot_ms: u8,
    #[serde(default)]
    pub over: u8,
}

impl WireWorld {
    pub fn of(w: &ChainWorld) -> WireWorld {
        WireWorld {
            core_version: w.core_version,
            beat: w.beat,
            gate_reached: w.gate_reached,
            gate_tick: w.gate_tick,
            world_b64: base64::engine::general_purpose::STANDARD.encode(&w.bytes),
            cur_intents: intents_hex(&w.cur_intents),
            live_mask: w.live_mask,
            auto_mask: w.auto_mask,
            elig_mask: w.elig_mask,
            drop_cut: w.drop_cut,
            drops: hex::encode(&w.drops),
            world_account: None,
            deadline_slot: w.deadline_slot,
            slot: w.slot,
            slot_ms: w.slot_ms,
            over: w.over,
        }
    }
    pub fn world(&self) -> Option<ChainWorld> {
        Some(ChainWorld {
            core_version: self.core_version,
            beat: self.beat,
            gate_reached: self.gate_reached,
            gate_tick: self.gate_tick,
            bytes: base64::engine::general_purpose::STANDARD.decode(&self.world_b64).ok()?,
            cur_intents: intents_of(&self.cur_intents)?,
            live_mask: self.live_mask,
            auto_mask: self.auto_mask,
            elig_mask: self.elig_mask,
            drop_cut: self.drop_cut,
            drops: hex::decode(&self.drops).ok()?,
            deadline_slot: self.deadline_slot,
            slot: self.slot,
            slot_ms: self.slot_ms,
            over: self.over,
        })
    }
}

/// `ChainError` ↔ `{"error": {"code": 6101, "name": "WrongBeat", "expected": 3}}` (program errors) or
/// `{"error": {"name": "UnknownMatch"}}`.
pub fn error_json(e: &ChainError) -> Value {
    let mut v = json!({"name": error_name(e)});
    if let Some(c) = e.code() {
        v["code"] = c.into();
    }
    if let ChainError::WrongBeat { expected } = e {
        v["expected"] = (*expected).into();
    }
    if let ChainError::CommitMismatch { existing: Some(c) } = e {
        v["existing"] = hex::encode(c).into();
    }
    if let ChainError::Transport(m) = e {
        v["message"] = m.clone().into();
    }
    json!({"error": v})
}

pub fn error_name(e: &ChainError) -> &'static str {
    match e {
        ChainError::GateOff => "GateOff",
        ChainError::WrongBeat { .. } => "WrongBeat",
        ChainError::NotAgentSeat => "NotAgentSeat",
        ChainError::SlotOut => "SlotOut",
        ChainError::AlreadyCommitted => "AlreadyCommitted",
        ChainError::CommitClosed => "CommitClosed",
        ChainError::NoCommit => "NoCommit",
        ChainError::BadRevealHash => "BadRevealHash",
        ChainError::RevealNotOpen => "RevealNotOpen",
        ChainError::AlreadyRevealed => "AlreadyRevealed",
        ChainError::GateNotReached => "GateNotReached",
        ChainError::DecisionOpen => "DecisionOpen",
        ChainError::MatchOver => "MatchOver",
        ChainError::GateBadArg => "GateBadArg",
        ChainError::BadDropQueue => "BadDropQueue",
        ChainError::Unauthorized => "Unauthorized",
        ChainError::InvalidSlot => "InvalidSlot",
        ChainError::SlotNotAlive => "SlotNotAlive",
        ChainError::InvalidChampion => "InvalidChampion",
        ChainError::AlreadyJoined => "AlreadyJoined",
        ChainError::BadArenaState => "BadArenaState",
        ChainError::SessionInvalid => "SessionInvalid",
        ChainError::CommitMismatch { .. } => "CommitMismatch",
        ChainError::BridgeAuth => "BridgeAuth",
        ChainError::UnknownMatch => "UnknownMatch",
        ChainError::Ahead { .. } => "Ahead",
        ChainError::Transport(_) => "Transport",
    }
}

pub fn error_of(v: &Value) -> ChainError {
    let e = &v["error"];
    let name = e["name"].as_str().unwrap_or("");
    // bridge-api v1.2 §4: the name is authoritative; the code is used only when there is no known name
    let by_name = match name {
        "GateOff" => Some(ChainError::GateOff),
        "WrongBeat" => Some(ChainError::WrongBeat { expected: e["expected"].as_u64().unwrap_or(0) as u32 }),
        "NotAgentSeat" => Some(ChainError::NotAgentSeat),
        "SlotOut" => Some(ChainError::SlotOut),
        "AlreadyCommitted" => Some(ChainError::AlreadyCommitted),
        "CommitClosed" => Some(ChainError::CommitClosed),
        "NoCommit" => Some(ChainError::NoCommit),
        "BadRevealHash" => Some(ChainError::BadRevealHash),
        "RevealNotOpen" => Some(ChainError::RevealNotOpen),
        "AlreadyRevealed" => Some(ChainError::AlreadyRevealed),
        "GateNotReached" => Some(ChainError::GateNotReached),
        "DecisionOpen" => Some(ChainError::DecisionOpen),
        "MatchOver" => Some(ChainError::MatchOver),
        "GateBadArg" => Some(ChainError::GateBadArg),
        "BadDropQueue" => Some(ChainError::BadDropQueue),
        "Unauthorized" => Some(ChainError::Unauthorized),
        "InvalidSlot" => Some(ChainError::InvalidSlot),
        "SlotNotAlive" => Some(ChainError::SlotNotAlive),
        "InvalidChampion" => Some(ChainError::InvalidChampion),
        "AlreadyJoined" => Some(ChainError::AlreadyJoined),
        "BadArenaState" => Some(ChainError::BadArenaState),
        "SessionInvalid" => Some(ChainError::SessionInvalid),
        "CommitMismatch" => Some(ChainError::CommitMismatch { existing: e["existing"].as_str().and_then(hex32) }),
        "UnknownMatch" => Some(ChainError::UnknownMatch),
        _ => None,
    };
    if let Some(x) = by_name {
        return x;
    }
    match e["code"].as_u64().map(|c| c as u32) {
        Some(6100) => ChainError::GateOff,
        Some(6101) => ChainError::WrongBeat { expected: e["expected"].as_u64().unwrap_or(0) as u32 },
        Some(6102) => ChainError::NotAgentSeat,
        Some(6103) => ChainError::SlotOut,
        Some(6104) => ChainError::AlreadyCommitted,
        Some(6105) => ChainError::CommitClosed,
        Some(6106) => ChainError::NoCommit,
        Some(6107) => ChainError::BadRevealHash,
        Some(6108) => ChainError::RevealNotOpen,
        Some(6109) => ChainError::AlreadyRevealed,
        Some(6110) => ChainError::GateNotReached,
        Some(6111) => ChainError::DecisionOpen,
        Some(6112) => ChainError::MatchOver,
        Some(6113) => ChainError::GateBadArg,
        Some(6114) => ChainError::BadDropQueue,
        Some(6000) => ChainError::Unauthorized,
        Some(6005) => ChainError::InvalidSlot,
        Some(6006) => ChainError::SlotNotAlive,
        Some(6011) => ChainError::InvalidChampion,
        Some(6024) => ChainError::AlreadyJoined,
        Some(6025) => ChainError::BadArenaState,
        Some(6027) => ChainError::SessionInvalid,
        _ => ChainError::Transport(format!("bridge error: {}", e)),
    }
}

/// Events pushed by the bridge to `POST /internal/v1/chain-events`.
pub fn event_json(e: &ChainEvent) -> Value {
    let m = |k: &MatchKeys| serde_json::to_value(WireMatch::of(k)).unwrap();
    match e {
        ChainEvent::GatedStart { m: k, agent_mask, core_version, seed } => json!({"kind": "GatedStart", "m": m(k), "agent_mask": agent_mask, "core_version": core_version, "seed": hex::encode(seed)}),
        ChainEvent::IntentCommitted { m: k, beat, slot, commit, tx } => json!({"kind": "IntentCommitted", "m": m(k), "beat": beat, "slot": slot, "commit": hex::encode(commit), "tx": tx.0}),
        ChainEvent::IntentRevealed { m: k, beat, slot, code, arg, tx } => json!({"kind": "IntentRevealed", "m": m(k), "beat": beat, "slot": slot, "code": code, "arg": arg, "tx": tx.0}),
        ChainEvent::BeatAdvanced { m: k, beat, start_tick, deadline_slot, live_mask, auto_mask, intents, drop_cut, tx } => {
            json!({"kind": "BeatAdvanced", "m": m(k), "beat": beat, "start_tick": start_tick, "deadline_slot": deadline_slot, "live_mask": live_mask, "auto_mask": auto_mask, "intents": intents_hex(intents), "drop_cut": drop_cut, "tx": tx.0})
        }
        ChainEvent::Aborted { m: k, tx } => json!({"kind": "Aborted", "m": m(k), "tx": tx.0}),
        ChainEvent::GateReached { m: k, beat, tick, deadline_slot } => json!({"kind": "GateReached", "m": m(k), "beat": beat, "tick": tick, "deadline_slot": deadline_slot}),
        ChainEvent::Settled { m: k, champion, tx } => json!({"kind": "Settled", "m": m(k), "champion": champion, "tx": tx.0}),
        ChainEvent::MarketsOpened { m: k, markets, drop_queue, tx } => json!({"kind": "MarketsOpened", "m": m(k), "tx": tx.0, "markets": markets, "drop_queue": drop_queue}),
        ChainEvent::DropBought { m: k, index, kind, by, tick, beat_seen } => json!({"kind": "DropBought", "m": m(k), "index": index, "kind_id": kind, "by": by, "tick": tick, "beat_seen": beat_seen}),
        ChainEvent::MarketsSettled { m: k, markets, txs } => {
            let ms: Vec<Value> = markets
                .iter()
                .map(|x| match x.status {
                    Some(st) => json!({"k": x.k, "status": st, "label": x.label, "refund": x.refund, "winners": x.winners, "pool": x.pool.to_string(), "winning_stake": x.winning_stake.to_string(), "bets": x.bets}),
                    None => json!({"k": x.k, "status": null}),
                })
                .collect();
            json!({"kind": "MarketsSettled", "m": m(k), "markets": ms, "txs": txs})
        }
        ChainEvent::CrownToVault { m: k, asset, vault, tx } => json!({"kind": "CrownToVault", "m": m(k), "asset": asset, "vault": vault, "tx": tx.0}),
        ChainEvent::EconCommitted { m: k, txs } => json!({"kind": "EconCommitted", "m": m(k), "txs": txs}),
    }
}

pub fn event_of(v: &Value) -> Option<ChainEvent> {
    let m: MatchKeys = serde_json::from_value::<WireMatch>(v["m"].clone()).ok()?.keys()?;
    if v["kind"] == "ProgramData" {
        // a raw `Program data:` log line of this match's transaction (program-gated.md v1.1 §8), decoded here
        let e = super::events::decode_log(v["data"].as_str()?)?;
        return e.to_chain_event(m, TxRef(v["tx"].as_str().unwrap_or_default().to_string()));
    }
    let u = |k: &str| v[k].as_u64();
    let tx = || TxRef(v["tx"].as_str().unwrap_or_default().to_string());
    Some(match v["kind"].as_str()? {
        "GatedStart" => ChainEvent::GatedStart { m, agent_mask: u("agent_mask")? as u16, core_version: u("core_version")? as u16, seed: hex32(v["seed"].as_str()?)? },
        "IntentCommitted" => ChainEvent::IntentCommitted { m, beat: u("beat")? as u32, slot: u("slot")? as u8, commit: hex32(v["commit"].as_str()?)?, tx: tx() },
        "IntentRevealed" => ChainEvent::IntentRevealed { m, beat: u("beat")? as u32, slot: u("slot")? as u8, code: u("code")? as u8, arg: v["arg"].as_i64()? as i8, tx: tx() },
        "BeatAdvanced" => ChainEvent::BeatAdvanced {
            m,
            beat: u("beat")? as u32,
            start_tick: u("start_tick")? as u32,
            deadline_slot: u("deadline_slot").unwrap_or(0),
            live_mask: u("live_mask")? as u16,
            auto_mask: u("auto_mask")? as u16,
            intents: intents_of(v["intents"].as_str()?)?,
            drop_cut: u("drop_cut").unwrap_or(0) as u8,
            tx: tx(),
        },
        "GateReached" => ChainEvent::GateReached { m, beat: u("beat")? as u32, tick: u("tick")? as u32, deadline_slot: u("deadline_slot").unwrap_or(0) },
        "Settled" => ChainEvent::Settled { m, champion: u("champion")? as u8, tx: tx() },
        "Aborted" => ChainEvent::Aborted { m, tx: tx() },
        // bridge-api v1.3 (markets.md §9.3, W3c Crown): accepted since frames.md v1.1
        "MarketsOpened" => ChainEvent::MarketsOpened {
            m,
            markets: v["markets"].as_array()?.iter().map(|x| x.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?,
            drop_queue: v["drop_queue"].as_str().unwrap_or_default().to_string(),
            tx: tx(),
        },
        "DropBought" => ChainEvent::DropBought { m, index: u("index")? as u8, kind: u("kind_id")? as u8, by: v["by"].as_str().unwrap_or_default().to_string(), tick: u("tick").unwrap_or(0) as u32, beat_seen: u("beat_seen").map(|b| b as u32) },
        "MarketsSettled" => ChainEvent::MarketsSettled {
            m,
            markets: v["markets"].as_array()?.iter().map(market_settled_of).collect::<Option<Vec<_>>>()?,
            txs: strings(&v["txs"]),
        },
        "CrownToVault" => ChainEvent::CrownToVault { m, asset: v["asset"].as_str()?.to_string(), vault: v["vault"].as_str().unwrap_or_default().to_string(), tx: tx() },
        "EconCommitted" => ChainEvent::EconCommitted { m, txs: strings(&v["txs"]) },
        _ => return None,
    })
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// A u64 sent as a decimal string (the bridge's bigint amounts) or a number.
fn u64_of(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn market_settled_of(x: &Value) -> Option<super::markets::MarketSettled> {
    let k = x["k"].as_u64()? as u8;
    let Some(st) = x["status"].as_u64() else { return Some(super::markets::MarketSettled { k, ..Default::default() }) };
    Some(super::markets::MarketSettled {
        k,
        status: Some(st as u8),
        label: x["label"].as_u64().unwrap_or(0) as u8,
        refund: x["refund"].as_u64().unwrap_or(0) as u8,
        winners: x["winners"].as_u64().unwrap_or(0) as u16,
        pool: u64_of(&x["pool"]).unwrap_or(0),
        winning_stake: u64_of(&x["winning_stake"]).unwrap_or(0),
        bets: x["bets"].as_u64().unwrap_or(0) as u32,
    })
}
