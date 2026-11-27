//! Gateway configuration from `ARENA_*` env vars (doc 04 §10, README). Secrets are not read here: they have their own
//! redacted types (`commit::SaltKey`, `auth::Secret`) so a `Config` can be logged.

use std::time::Duration;

/// How empty seats are filled when fewer than 12 agents show up (D-A1-1; decision for Akash, see
/// `docs/arena/decisions/W2-DECISIONS.md`). The program's roster is always 12 slots (`start_sim` calls
/// `start_match(…, 12, …)`), so a smaller roster is not an option without a W3 change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatFill {
    /// Every empty seat gets a house agent: an all-agent roster, the normal ladder 12 → 8, 5, 3, 1 (default).
    House,
    /// House agents fill up to `min_agents`, bots take the rest: a mixed roster, the League ladder over the agents.
    Mixed,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub bind: String,
    pub public_url: String,
    pub maps_dir: std::path::PathBuf,
    pub state_dir: std::path::PathBuf,
    /// Decision deadline per beat (AR-01: 10 s; missing or late = AUTO).
    pub beat_deadline: Duration,
    /// Lobby wait after the first agent joins.
    pub lobby: Duration,
    pub seat_fill: SeatFill,
    /// Minimum agent seats a match starts with (≥ 4, the director's minimum roster; `Mixed` fills to it).
    pub min_agents: u8,
    /// House persona ids (seat ids are `house-<persona>`; extra seats cycle with a numeric suffix).
    pub house_personas: Vec<String>,
    /// Chain: `mock` (in-process, default) or `bridge` (W4 over HTTP, W2d).
    pub chain: String,
    pub bridge_url: Option<String>,
    /// The rollup's JSON-RPC (`ARENA_ER_RPC_URL`): with it the gateway reads the chain World itself by polling
    /// (doc 17 §8); without it, it polls the bridge's `/world`.
    pub er_rpc_url: Option<String>,
    /// World poll period (`ARENA_WORLD_POLL_MS`, default 150, as `packages/chain` `rollup.ts`).
    pub world_poll: Duration,
    pub byte: ByteCfg,
}

/// The Byte contract's switches (doc 05; one per [ASK BYTE] answer that is still unknown, proof §6). Each likely
/// answer from Byte is a config change here, not a rewrite.
#[derive(Clone, Debug)]
pub struct ByteCfg {
    /// Caster: `entry` = a second Byte game entry whose `start` body carries `role: caster` (GS §9: no per-agent
    /// roles); `role` = one game entry, the caster passes `role` itself.
    pub caster: String,
    /// After a player is knocked out: `watch` = the run stays open, the agent calls the `watch` intent (a ≤ 10 s
    /// long-poll per call); `finish_on_out` = the run finishes when the player is out (saves calls).
    pub spectate: String,
    /// The spectator page (`watchUrl`); `{{rid}}` is a saved variable (GS §6: an unsaved one embeds nothing).
    pub watch_url: String,
    /// Default of the `chaos` lobby option (Byte points bets with map-wide crowd chaos: unanswered, GS §14).
    pub chaos_default: bool,
    /// Where caster predictions are sealed: `gateway` (held by the gateway until they resolve) or `private_er`
    /// (MagicBlock Private ER, once W4 wires it). Only changes wording the agents read.
    pub sealed: String,
    /// Call budget per run (GS §4: 400 unless raised); the server logs when a run passes 80 %.
    pub max_calls: u32,
    /// A Byte agent's intent is held for this many decision beats (re-committed by the gateway while still valid);
    /// 1 = every beat is a fresh decision (default). 2 roughly halves a run's calls. A product decision (Q5).
    pub hold_beats: u8,
}

impl Default for ByteCfg {
    fn default() -> Self {
        ByteCfg { caster: "entry".into(), spectate: "watch".into(), watch_url: "https://fallrush.fun/arena/{{rid}}".into(), chaos_default: true, sealed: "gateway".into(), max_calls: 400, hold_beats: 1 }
    }
}

pub const DIRECTOR_MIN_ROSTER: u8 = rush_core::rules::targets::MIN_PLAYERS as u8;
pub const DEFAULT_PERSONAS: [&str; 5] = ["bolt", "nell", "goblin", "prof", "chaos"];

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl Default for Config {
    fn default() -> Self {
        Config {
            bind: "127.0.0.1:8790".into(),
            public_url: "http://127.0.0.1:8790".into(),
            maps_dir: "maps".into(),
            state_dir: "state".into(),
            beat_deadline: Duration::from_millis(10_000),
            lobby: Duration::from_millis(15_000),
            seat_fill: SeatFill::House,
            min_agents: 6,
            house_personas: DEFAULT_PERSONAS.iter().map(|s| s.to_string()).collect(),
            chain: "mock".into(),
            bridge_url: None,
            er_rpc_url: None,
            world_poll: Duration::from_millis(150),
            byte: ByteCfg::default(),
        }
    }
}

impl Config {
    /// Reads the environment; refuses invalid values with a sentence naming the variable (never a value).
    pub fn from_env() -> Result<Config, String> {
        let mut c = Config::default();
        if let Some(v) = env("ARENA_BIND") {
            c.bind = v;
        }
        if let Some(v) = env("ARENA_PUBLIC_URL") {
            c.public_url = v;
        }
        if let Some(v) = env("ARENA_MAPS_DIR") {
            c.maps_dir = v.into();
        }
        if let Some(v) = env("ARENA_STATE_DIR") {
            c.state_dir = v.into();
        }
        let ms = |k: &str| -> Result<Option<u64>, String> { env(k).map(|v| v.parse::<u64>().map_err(|_| format!("{k} must be a number of milliseconds"))).transpose() };
        if let Some(v) = ms("ARENA_BEAT_DEADLINE_MS")? {
            if !(1_000..=60_000).contains(&v) {
                return Err("ARENA_BEAT_DEADLINE_MS must be 1000..=60000".into());
            }
            c.beat_deadline = Duration::from_millis(v);
        }
        if let Some(v) = ms("ARENA_LOBBY_MS")? {
            c.lobby = Duration::from_millis(v);
        }
        if let Some(v) = env("ARENA_SEAT_FILL") {
            c.seat_fill = match v.as_str() {
                "house" => SeatFill::House,
                "mixed" => SeatFill::Mixed,
                _ => return Err("ARENA_SEAT_FILL must be house or mixed".into()),
            };
        }
        if let Some(v) = env("ARENA_MIN_AGENTS") {
            c.min_agents = v.parse().map_err(|_| "ARENA_MIN_AGENTS must be a number")?;
        }
        if !(DIRECTOR_MIN_ROSTER..=12).contains(&c.min_agents) {
            return Err(format!("ARENA_MIN_AGENTS must be {DIRECTOR_MIN_ROSTER}..=12 (the director's minimum roster)"));
        }
        if let Some(v) = env("ARENA_HOUSE_PERSONAS") {
            c.house_personas = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            if c.house_personas.is_empty() || c.house_personas.iter().any(|p| !p.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())) {
                return Err("ARENA_HOUSE_PERSONAS must be a comma list of lowercase ids".into());
            }
        }
        if let Some(v) = env("ARENA_CHAIN") {
            if v != "mock" && v != "bridge" {
                return Err("ARENA_CHAIN must be mock or bridge".into());
            }
            c.chain = v;
        }
        c.bridge_url = env("ARENA_BRIDGE_URL");
        c.er_rpc_url = env("ARENA_ER_RPC_URL");
        if let Some(v) = ms("ARENA_WORLD_POLL_MS")? {
            if !(50..=2_000).contains(&v) {
                return Err("ARENA_WORLD_POLL_MS must be 50..=2000".into());
            }
            c.world_poll = Duration::from_millis(v);
        }
        let pick = |k: &str, ok: &[&str], cur: &mut String| -> Result<(), String> {
            if let Some(v) = env(k) {
                if !ok.contains(&v.as_str()) {
                    return Err(format!("{k} must be one of {}", ok.join(", ")));
                }
                *cur = v;
            }
            Ok(())
        };
        pick("ARENA_BYTE_CASTER", &["entry", "role"], &mut c.byte.caster)?;
        pick("ARENA_BYTE_SPECTATE", &["watch", "finish_on_out"], &mut c.byte.spectate)?;
        pick("ARENA_BYTE_SEALED", &["gateway", "private_er"], &mut c.byte.sealed)?;
        if let Some(v) = env("ARENA_BYTE_WATCH_URL") {
            c.byte.watch_url = v;
        }
        if let Some(v) = env("ARENA_BYTE_CHAOS_DEFAULT") {
            c.byte.chaos_default = v == "true" || v == "1";
        }
        if let Some(v) = env("ARENA_BYTE_MAX_CALLS") {
            c.byte.max_calls = v.parse().map_err(|_| "ARENA_BYTE_MAX_CALLS must be a number")?;
        }
        if let Some(v) = env("ARENA_BYTE_HOLD_BEATS") {
            c.byte.hold_beats = v.parse().ok().filter(|h| (1..=4).contains(h)).ok_or("ARENA_BYTE_HOLD_BEATS must be 1..=4")?;
        }
        if c.chain == "bridge" && c.bridge_url.is_none() {
            return Err("ARENA_CHAIN=bridge needs ARENA_BRIDGE_URL".into());
        }
        Ok(c)
    }
}
