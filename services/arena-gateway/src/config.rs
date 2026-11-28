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
    /// FIN-01 (G1): the Crown claim key every house seat carries (`ARENA_HOUSE_CLAIM_PUBKEY_FILE`, a file holding one
    /// base58 public key of a dedicated claim-only wallet), so a house champion's Crown is minted to the ArenaVault
    /// and claimable by the operator (CP-02 model A, disclosed: "house champion, operator-claimed"). `None`: house
    /// seats join without one and a house champion's receipt is NO_CROWN.
    pub house_claim: Option<[u8; 32]>,
    /// H0b: `ARENA_LOCAL_STACK=1` marks a local chain stack (R5, W5 realchain): with a loopback public URL, a bridge
    /// gateway may keep the placeholder watchUrl. Never set on devnet / prod.
    pub local_stack: bool,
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
    /// F-budget: worlds running or in a lobby at once (`ARENA_MAX_LIVE_WORLDS`); a start that would open one more is
    /// refused in words. `None` = no cap. On a real chain every world costs devnet SOL (A6: ~0.015 SOL a match).
    pub max_live_worlds: Option<u32>,
    /// F-budget: worlds opened in any 24 h (`ARENA_MAX_NEW_WORLDS_PER_DAY`). `None` = no cap.
    pub max_new_worlds_per_day: Option<u32>,
}

impl Default for ByteCfg {
    fn default() -> Self {
        ByteCfg { caster: "entry".into(), spectate: "watch".into(), watch_url: format!("{APP_URL}/arena/{{{{rid}}}}"), chaos_default: true, sealed: "gateway".into(), max_calls: 400, hold_beats: 1, max_live_worlds: None, max_new_worlds_per_day: None }
    }
}

/// H0: a non-routable host (`.invalid` never resolves, RFC 2606). A bridge gateway refuses it as its public URL or
/// watchUrl; local stacks and tests use it. The defaults name our host, `APP_URL` (FIN-07).
pub const PLACEHOLDER_HOST: &str = "https://arena.example.invalid";

/// The live game's domain: no gateway URL may name it or a subdomain of it (hard rule 1), with one exception (FIN-07).
pub const LIVE_DOMAIN: &str = "fallrush.fun";

/// FIN-07 (Akash): the Arena's own host, on its own VPS. The one fallrush.fun host we may name, exactly this host, over
/// https / wss only, with no user info, and only as `ARENA_PUBLIC_URL` / `ARENA_BYTE_WATCH_URL` (the bridge and the
/// rollup RPC are never on it). The apex, `www.` and every other subdomain stay refused.
pub const APP_HOST: &str = "app.fallrush.fun";
/// FIN-07: the Arena's public URL (gateway `/v1/*`, spectator `/arena/{rid}`, `/2d/`, relay `/relay`).
pub const APP_URL: &str = "https://app.fallrush.fun";

/// H0b: the host of a URL we accept, or why not. Strict on purpose (no `url` crate offline): the scheme must be
/// http / https / ws / wss; no `\`, whitespace, control or non-ASCII character anywhere (parsers disagree on those:
/// `https://fallrush.fun\@ours.example`, fullwidth dots); no `%` in the authority; the host must not be empty.
pub fn host_of(url: &str) -> Result<String, &'static str> {
    if url.chars().any(|ch| ch == '\\' || ch.is_whitespace() || ch.is_control() || !ch.is_ascii()) {
        return Err("must be plain ASCII with no backslash or whitespace");
    }
    let lower = url.to_ascii_lowercase();
    let rest = ["https://", "http://", "wss://", "ws://"].iter().find_map(|p| lower.strip_prefix(p)).ok_or("must start with http://, https://, ws:// or wss://")?;
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    if auth.contains('%') {
        return Err("must not percent-encode the host");
    }
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let host = if let Some(v6) = auth.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { auth.split(':').next().unwrap_or("") };
    let host = host.trim_end_matches('.');
    if host.is_empty() {
        return Err("must name a host");
    }
    Ok(host.to_string())
}

fn names_live(host: &str) -> bool {
    host == LIVE_DOMAIN || host.ends_with(&format!(".{LIVE_DOMAIN}"))
}

/// FIN-07: `url` is the Arena's exact host over https / wss (no user info, default or `:443` port). `host_of` must
/// already have accepted it.
pub fn is_app_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let Some(rest) = ["https://", "wss://"].iter().find_map(|p| lower.strip_prefix(p)) else { return false };
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = auth.strip_suffix(":443").unwrap_or(auth);
    host.trim_end_matches('.') == APP_HOST && !host.ends_with("..")
}

fn is_placeholder(host: &str) -> bool {
    host == "invalid" || host.ends_with(".invalid")
}

fn is_loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// H0: the host rules, checked after the environment is read. Every configured URL must parse (`host_of`) and none may
/// name fallrush.fun (any chain), except `https://app.fallrush.fun` as the public / watch URL (FIN-07, `is_app_url`). On `ARENA_CHAIN=bridge` (devnet / prod) the public URL and the Byte `watchUrl` must
/// be our real hosts, not the placeholder (set `ARENA_PUBLIC_URL`, `ARENA_BYTE_WATCH_URL`). Only an explicit local
/// chain stack (`ARENA_LOCAL_STACK=1`, set by the R5 driver and the W5 realchain batch) on a loopback public URL may
/// keep the placeholder watchUrl: nothing there is published.
pub fn check_hosts(c: &Config) -> Result<(), String> {
    let urls = [("ARENA_PUBLIC_URL", Some(c.public_url.as_str())), ("ARENA_BYTE_WATCH_URL", Some(c.byte.watch_url.as_str())), ("ARENA_BRIDGE_URL", c.bridge_url.as_deref()), ("ARENA_ER_RPC_URL", c.er_rpc_url.as_deref())];
    let mut hosts = Vec::new();
    for (k, v) in urls {
        let Some(v) = v else { continue };
        let h = host_of(v).map_err(|why| format!("{k} {why}"))?;
        let app_ok = matches!(k, "ARENA_PUBLIC_URL" | "ARENA_BYTE_WATCH_URL") && is_app_url(v);
        if names_live(&h) && !app_ok {
            return Err(format!("{k} must not name {LIVE_DOMAIN} (the live Fall Rush game; only {APP_URL} is ours, FIN-07)"));
        }
        hosts.push(h);
    }
    let (public, watch) = (&hosts[0], &hosts[1]);
    if c.chain == "bridge" && is_placeholder(public) {
        return Err("ARENA_CHAIN=bridge needs ARENA_PUBLIC_URL (our gateway host; not the placeholder)".into());
    }
    if c.chain == "bridge" && is_placeholder(watch) && !(c.local_stack && is_loopback(public)) {
        return Err("ARENA_CHAIN=bridge needs ARENA_BYTE_WATCH_URL (our spectator host; the default is a placeholder)".into());
    }
    Ok(())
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
            house_claim: None,
            local_stack: false,
        }
    }
}

/// FIN-01: reads and checks the house claim key. Errors name the variable, never the file's content. The file holds a
/// public key only (a keypair file is refused: the gateway never holds the claim wallet's secret); it must not be
/// writable by group / others (whoever can edit it redirects every later house Crown); the all-zero key is refused
/// (the program would read it as "no claim key"). On a real chain (`bridge`) the key must equal ARENA_HOUSE_CLAIM_PIN,
/// so a changed file stops the gateway instead of silently redirecting Crowns.
pub fn house_claim(path: &std::path::Path, pin: Option<&str>, real_chain: bool) -> Result<[u8; 32], String> {
    const V: &str = "ARENA_HOUSE_CLAIM_PUBKEY_FILE";
    let text = read_owner_only(path).map_err(|why| format!("{V} {why}"))?;
    let t = text.trim();
    if t.starts_with('[') {
        return Err(format!("{V} must hold a base58 public key, not a keypair"));
    }
    let k: [u8; 32] = crate::auth::bs58_decode(t).and_then(|v| v.try_into().ok()).ok_or_else(|| format!("{V} must hold one base58 public key (32 bytes)"))?;
    if k == [0u8; 32] {
        return Err(format!("{V} holds the all-zero key (the program reads it as no claim key)"));
    }
    match pin {
        Some(p) => {
            let pk: [u8; 32] = crate::auth::bs58_decode(p).and_then(|v| v.try_into().ok()).ok_or("ARENA_HOUSE_CLAIM_PIN must be one base58 public key")?;
            if pk != k {
                return Err(format!("{V} does not hold the key ARENA_HOUSE_CLAIM_PIN pins"));
            }
        }
        None if real_chain => return Err(format!("{V} on ARENA_CHAIN=bridge needs ARENA_HOUSE_CLAIM_PIN (the expected public key)")),
        None => {}
    }
    Ok(k)
}

/// Reads a small config file that only this process's user may change: opened once without following a symlink, then
/// checked on that same descriptor (a regular file, owned by the effective uid, mode 0400 or 0600: no group / other
/// bits), so the file checked is the file read. Errors say what is wrong, never the content.
#[cfg(unix)]
fn read_owner_only(path: &std::path::Path) -> Result<String, &'static str> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let mut f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).map_err(|_| "cannot be read (a symlink is refused)")?;
    let m = f.metadata().map_err(|_| "cannot be read")?;
    if !m.file_type().is_file() {
        return Err("must be a regular file");
    }
    // SAFETY: geteuid has no preconditions and cannot fail
    if m.uid() != unsafe { libc::geteuid() } {
        return Err("must be owned by the user the gateway runs as");
    }
    if m.mode() & 0o177 != 0 {
        return Err("must be readable by its owner only (chmod 400)");
    }
    if m.len() > 4096 {
        return Err("is too large for one public key");
    }
    let mut s = String::new();
    f.read_to_string(&mut s).map_err(|_| "cannot be read")?;
    Ok(s)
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
        for (k, slot) in [("ARENA_MAX_LIVE_WORLDS", &mut c.byte.max_live_worlds), ("ARENA_MAX_NEW_WORLDS_PER_DAY", &mut c.byte.max_new_worlds_per_day)] {
            if let Some(v) = env(k) {
                *slot = Some(v.parse().ok().filter(|n| *n >= 1).ok_or(format!("{k} must be a number >= 1"))?);
            }
        }
        if c.chain == "bridge" && c.bridge_url.is_none() {
            return Err("ARENA_CHAIN=bridge needs ARENA_BRIDGE_URL".into());
        }
        match (env("ARENA_HOUSE_CLAIM_PUBKEY_FILE"), env("ARENA_HOUSE_CLAIM_PIN")) {
            (Some(path), pin) => c.house_claim = Some(house_claim(std::path::Path::new(&path), pin.as_deref(), c.chain == "bridge")?),
            (None, Some(_)) => return Err("ARENA_HOUSE_CLAIM_PIN is set but ARENA_HOUSE_CLAIM_PUBKEY_FILE is not".into()),
            (None, None) => {}
        }
        c.local_stack = env("ARENA_LOCAL_STACK").is_some_and(|v| v == "1");
        check_hosts(&c)?;
        Ok(c)
    }
}
