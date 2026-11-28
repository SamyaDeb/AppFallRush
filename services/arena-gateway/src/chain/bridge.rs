//! `HttpBridge`: the gateway's client for the W4 bridge (`schema/bridge-api.md`). Every mutating job carries an
//! `Idempotency-Key` that is a pure function of the job (`commit:<match>:<beat>:<slot>`, …), so a retry after a lost
//! response returns the first result instead of applying twice. Transport failures (connect errors, timeouts, 429,
//! 5xx) are retried with capped exponential backoff; program errors (`61xx`, the reused `60xx`, `CommitMismatch`; bridge-api v1.2 §4) are returned at once. Chain events come
//! back by push (`POST /internal/v1/chain-events`) and are fanned out by [`HttpBridge::ingest`].

use super::wire::{self, WireMatch, WireWorld};
use super::*;
use crate::auth::Secret;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::broadcast;

#[derive(Clone, Debug)]
pub struct Retry {
    pub attempts: u32,
    pub base: Duration,
    pub max: Duration,
    /// Per request.
    pub timeout: Duration,
    /// Long-polls (`deadline`, `gate`): how long one poll may wait server-side, and how long in total.
    pub poll: Duration,
    pub poll_total: Duration,
}

impl Default for Retry {
    fn default() -> Self {
        Retry { attempts: 6, base: Duration::from_millis(100), max: Duration::from_secs(2), timeout: Duration::from_secs(20), poll: Duration::from_secs(10), poll_total: Duration::from_secs(180) }
    }
}

/// The bridge's `MarketsOpened` event receiver and the Market accounts learned per match (frames.md v1.1 odds).
type MarketKeys = (broadcast::Receiver<ChainEvent>, std::collections::HashMap<MatchKeys, Vec<String>>);

pub struct HttpBridge {
    base: String,
    token: Secret,
    c: reqwest::Client,
    events: broadcast::Sender<ChainEvent>,
    pub retry: Retry,
    /// When set (`ARENA_ER_RPC_URL`), gates and deadlines are read from the rollup itself by 150 ms polling
    /// (doc 17 §8); otherwise the bridge's `/world` is polled at the same period. Never an account subscription.
    pub rpc: Option<super::rpc::RpcReader>,
    /// Poll period for `/world` when there is no RPC reader.
    pub every: Duration,
    accounts: std::sync::Mutex<std::collections::HashMap<MatchKeys, super::rpc::Accounts>>,
    /// frames.md v1.1 odds: the Market accounts of each match, from the bridge's `MarketsOpened` pushes (read off
    /// this bridge's own event channel when [`ChainBridge::markets`] is called).
    market_keys: std::sync::Mutex<MarketKeys>,
}

fn mpath(m: &MatchKeys) -> String {
    crate::auth::bs58(&m.match_)
}

impl HttpBridge {
    pub fn new(base: &str, token: Secret) -> HttpBridge {
        let (events, rx) = broadcast::channel(8192);
        HttpBridge { base: base.trim_end_matches('/').to_string(), token, c: reqwest::Client::new(), events, retry: Retry::default(), rpc: None, every: super::rpc::POLL, accounts: Default::default(), market_keys: std::sync::Mutex::new((rx, Default::default())) }
    }

    /// The Market accounts the bridge's `MarketsOpened` named for `m` (drains this bridge's own event channel).
    fn market_keys(&self, m: &MatchKeys) -> Option<Vec<String>> {
        let mut g = self.market_keys.lock().unwrap();
        let (rx, map) = &mut *g;
        loop {
            match rx.try_recv() {
                Ok(ChainEvent::MarketsOpened { m: k, markets, .. }) => {
                    map.insert(k, markets);
                }
                Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
        map.get(m).cloned()
    }

    /// Feeds one pushed chain event to the subscribers (the `/internal/v1/chain-events` route calls this).
    pub fn ingest(&self, e: ChainEvent) {
        let _ = self.events.send(e);
    }
    pub fn sender(&self) -> broadcast::Sender<ChainEvent> {
        self.events.clone()
    }

    async fn call(&self, post: bool, path: &str, body: Option<Value>, idem: Option<&str>, timeout: Duration) -> ChainResult<Value> {
        let url = format!("{}{path}", self.base);
        let mut wait = self.retry.base;
        let mut last = String::new();
        for _ in 0..self.retry.attempts {
            let mut rq = if post { self.c.post(&url) } else { self.c.get(&url) };
            rq = rq.header("Authorization", self.token.bearer_value()).timeout(timeout);
            if let Some(k) = idem {
                rq = rq.header("Idempotency-Key", k);
            }
            if let Some(b) = &body {
                rq = rq.json(b);
            }
            match rq.send().await {
                Ok(r) => {
                    let st = r.status();
                    let v: Value = r.json().await.unwrap_or(Value::Null);
                    if st.is_success() {
                        return Ok(v);
                    }
                    if st.as_u16() == 401 || st.as_u16() == 403 {
                        // a configuration error: never retried, never read as a transport hiccup
                        return Err(ChainError::BridgeAuth);
                    }
                    if st.is_client_error() && st.as_u16() != 429 && st.as_u16() != 408 {
                        return Err(wire::error_of(&v));
                    }
                    last = format!("HTTP {st}");
                }
                Err(e) => last = if e.is_timeout() { "timeout".into() } else { "connect error".into() },
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(self.retry.max);
        }
        Err(ChainError::Transport(format!("bridge unreachable after {} attempts ({last})", self.retry.attempts)))
    }

    /// The match's accounts: from the create response, else from the bridge's `/world` (after a restart).
    async fn accounts(&self, m: &MatchKeys) -> ChainResult<super::rpc::Accounts> {
        if let Some(a) = self.accounts.lock().unwrap().get(m).cloned() {
            return Ok(a);
        }
        let v = self.call(false, &format!("/v1/matches/{}/world", mpath(m)), None, None, self.retry.timeout).await?;
        let world = v["world_account"].as_str().ok_or_else(|| ChainError::Transport("the bridge did not name the WorldAcc (world_account)".into()))?;
        let a = super::rpc::Accounts { arena: crate::auth::bs58(&m.arena), world: world.to_string() };
        self.accounts.lock().unwrap().insert(*m, a.clone());
        Ok(a)
    }

    /// Polls the bridge's `/world` every `every` (one request in flight) until `pred` holds.
    async fn poll_world(&self, m: &MatchKeys, what: &str, pred: impl Fn(&ChainWorld) -> bool) -> ChainResult<ChainWorld> {
        let until = tokio::time::Instant::now() + self.retry.poll_total;
        loop {
            let t0 = tokio::time::Instant::now();
            let w = self.read_world(m).await?;
            if pred(&w) {
                return Ok(w);
            }
            if t0 >= until {
                return Err(ChainError::Transport(format!("{what}: timed out")));
            }
            tokio::time::sleep_until(t0 + self.every).await;
        }
    }

    async fn poll(&self, path: &str) -> ChainResult<Value> {
        let until = tokio::time::Instant::now() + self.retry.poll_total;
        loop {
            let v = self.call(false, &format!("{path}&wait_ms={}", self.retry.poll.as_millis()), None, None, self.retry.poll + Duration::from_secs(5)).await?;
            if v["ready"] == true {
                return Ok(v);
            }
            if tokio::time::Instant::now() >= until {
                return Err(ChainError::Transport(format!("long-poll {path} timed out")));
            }
        }
    }
}

impl Secret {
    /// `Bearer <secret>` for an outgoing request header. Never log the result.
    pub fn bearer_value(&self) -> String {
        format!("Bearer {}", String::from_utf8_lossy(self.raw()))
    }
}

#[async_trait::async_trait]
impl ChainBridge for HttpBridge {
    async fn create_match(&self, spec: &MatchSpec) -> ChainResult<MatchKeys> {
        let mut nonce = [0u8; 12];
        getrandom::fill(&mut nonce).map_err(|_| ChainError::Transport("OS RNG".into()))?;
        let key = format!("create:{}", hex::encode(nonce));
        let seats: Vec<Value> = spec.seats.iter().map(|x| json!({"slot": x.slot, "claim_key": x.claim_key.map(|k| crate::auth::bs58(&k)), "callsign": x.callsign})).collect();
        let body = json!({"agent_mask": spec.agent_mask, "window_ms": spec.window_ms, "final_alive": spec.final_alive, "seed": spec.seed.map(hex::encode), "seats": seats});
        // bridge-api v1.2 §2: 6 attempts × 60 s, one Idempotency-Key for all of them (the bridge joins a retry onto the
        // create still in flight)
        let v = self.call(true, "/v1/matches", Some(body), Some(&key), self.retry.timeout.max(Duration::from_secs(60))).await?;
        let m = serde_json::from_value::<WireMatch>(v.clone()).ok().and_then(|w| w.keys()).ok_or_else(|| ChainError::Transport("bad create response".into()))?;
        if let Some(world) = v["world_account"].as_str() {
            self.accounts.lock().unwrap().insert(m, super::rpc::Accounts { arena: crate::auth::bs58(&m.arena), world: world.to_string() });
        }
        if let (Some(seed), Some(cv)) = (v["seed"].as_str().and_then(wire::hex32), v["core_version"].as_u64()) {
            self.ingest(ChainEvent::GatedStart { m, agent_mask: spec.agent_mask, core_version: cv as u16, seed });
        }
        Ok(m)
    }

    async fn commit(&self, m: &MatchKeys, beat: u32, slot: u8, commitment: [u8; 32]) -> ChainResult<TxRef> {
        let p = mpath(m);
        let v = self.call(true, &format!("/v1/matches/{p}/commit"), Some(json!({"beat": beat, "slot": slot, "commit": hex::encode(commitment)})), Some(&format!("commit:{p}:{beat}:{slot}")), self.retry.timeout).await?;
        Ok(TxRef(v["tx"].as_str().unwrap_or_default().to_string()))
    }

    async fn reveal(&self, m: &MatchKeys, beat: u32, slot: u8, code: u8, arg: i8, salt: [u8; 16]) -> ChainResult<TxRef> {
        let p = mpath(m);
        let body = json!({"beat": beat, "slot": slot, "code": code, "arg": arg, "salt": hex::encode(salt)});
        let v = self.call(true, &format!("/v1/matches/{p}/reveal"), Some(body), Some(&format!("reveal:{p}:{beat}:{slot}")), self.retry.timeout).await?;
        Ok(TxRef(v["tx"].as_str().unwrap_or_default().to_string()))
    }

    async fn advance(&self, m: &MatchKeys, beat: u32) -> ChainResult<TxRef> {
        let p = mpath(m);
        let v = self.call(true, &format!("/v1/matches/{p}/advance"), Some(json!({"beat": beat})), Some(&format!("advance:{p}:{beat}")), self.retry.timeout).await?;
        Ok(TxRef(v["tx"].as_str().unwrap_or_default().to_string()))
    }

    async fn await_deadline(&self, m: &MatchKeys, beat: u32) -> ChainResult<()> {
        if let Some(r) = &self.rpc {
            return r.await_deadline(&self.accounts(m).await?, beat).await;
        }
        self.poll(&format!("/v1/matches/{}/deadline?beat={beat}", mpath(m))).await.map(|_| ())
    }

    async fn await_gate(&self, m: &MatchKeys, beat: u32) -> ChainResult<ChainWorld> {
        if let Some(r) = &self.rpc {
            // the World from the rollup itself; the DropQueue purchases still come from the bridge
            let mut w = r.await_gate(&self.accounts(m).await?, beat).await?;
            w.drops = self.read_world(m).await.map(|x| x.drops).unwrap_or_default();
            return Ok(w);
        }
        // review G3: exactly beat + 1; further ahead = a resync (the caller decides), never a match for this gate
        // M6: an aborted match (over = 2) ends the wait even if the Aborted push was lost
        let w = self.poll_world(m, &format!("gate of beat {beat}"), |w| (w.beat == beat + 1 && w.gate_reached) || w.beat > beat + 1 || w.over == 2).await?;
        if w.over == 2 {
            return Err(ChainError::GateOff);
        }
        if w.beat > beat + 1 {
            return Err(ChainError::Ahead { beat: w.beat });
        }
        Ok(w)
    }

    async fn read_world(&self, m: &MatchKeys) -> ChainResult<ChainWorld> {
        let v = self.call(false, &format!("/v1/matches/{}/world", mpath(m)), None, None, self.retry.timeout).await?;
        serde_json::from_value::<WireWorld>(v).ok().and_then(|w| w.world()).ok_or_else(|| ChainError::Transport("bad world response".into()))
    }

    async fn abort(&self, m: &MatchKeys, reason: &str) -> ChainResult<TxRef> {
        let p = mpath(m);
        let v = self.call(true, &format!("/v1/matches/{p}/abort"), Some(json!({"reason": reason})), Some(&format!("abort:{p}")), self.retry.timeout * 3).await?;
        Ok(TxRef(v["tx"].as_str().unwrap_or_default().to_string()))
    }

    fn subscribe(&self) -> broadcast::Receiver<ChainEvent> {
        self.events.subscribe()
    }

    /// The match's 5 Market accounts read from the rollup (`ARENA_ER_RPC_URL`; one `getMultipleAccounts`), once the
    /// bridge pushed `MarketsOpened`. Without a rollup reader or before that push: none (the odds stay empty until
    /// `MarketsSettled`).
    fn markets_known(&self, m: &MatchKeys) -> bool {
        self.rpc.is_some() && self.market_keys(m).is_some()
    }

    async fn markets(&self, m: &MatchKeys) -> ChainResult<Vec<super::markets::MarketView>> {
        let keys = self.market_keys(m);
        let (Some(r), Some(keys)) = (&self.rpc, keys) else { return Ok(Vec::new()) };
        let data = r.accounts(&keys).await?;
        Ok(data.iter().enumerate().filter_map(|(k, d)| super::markets::MarketView::decode(k as u8, d.as_deref()?)).filter(|v| v.match_account == m.match_).collect())
    }
}
