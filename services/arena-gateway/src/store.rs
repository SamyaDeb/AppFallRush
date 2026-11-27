//! Saved state (doc 04 §9, W2-D-21): per world a header file (written once, atomically) and an append-only beat log
//! (one JSON line per verified beat). Nothing secret is stored: salts are derived from `ARENA_SALT_KEY` (W2-D-04),
//! keys and tokens live only in the environment. A restart replays the log to the same hashes, then reconciles with
//! the chain (the authority) before the next beat.

use crate::arena::{BeatRecord, Rounds};
use crate::roster::Seat;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Header {
    pub v: u32,
    pub id: String,
    pub format: String,
    pub rounds: Rounds,
    pub seats: Vec<Seat>,
    pub seed: String,
    pub agent_mask: u16,
    pub final_alive: Option<u16>,
    /// The chain's names for the match (public account keys, hex).
    pub arena: String,
    pub match_: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Line {
    beat: u32,
    start_tick: u32,
    ticks: u32,
    intents: String,
    hash: String,
    live_mask: u16,
    verified: bool,
    #[serde(default)]
    drop_cut: u8,
    #[serde(default)]
    drops: String,
    /// base64 World bytes when this beat's World came from the chain (P0 reload / resync).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reload: Option<String>,
}

impl From<&BeatRecord> for Line {
    fn from(r: &BeatRecord) -> Line {
        Line { beat: r.beat, start_tick: r.start_tick, ticks: r.ticks, intents: hex::encode(r.intents.concat()), hash: format!("{:016x}", r.hash), live_mask: r.live_mask, verified: r.verified, drop_cut: r.drop_cut, drops: hex::encode(&r.drops), reload: r.reload.as_ref().map(|b| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b)) }
    }
}

impl Line {
    fn record(&self) -> Option<BeatRecord> {
        let raw = hex::decode(&self.intents).ok()?;
        if raw.len() != 24 {
            return None;
        }
        Some(BeatRecord {
            beat: self.beat,
            start_tick: self.start_tick,
            ticks: self.ticks,
            intents: core::array::from_fn(|s| [raw[2 * s], raw[2 * s + 1]]),
            hash: u64::from_str_radix(&self.hash, 16).ok()?,
            live_mask: self.live_mask,
            verified: self.verified,
            drop_cut: self.drop_cut,
            drops: hex::decode(&self.drops).ok()?,
            reload: match &self.reload {
                Some(b) => Some(base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b).ok()?),
                None => None,
            },
        })
    }
}

#[derive(Clone, Debug)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    pub fn new(dir: &Path) -> std::io::Result<Store> {
        std::fs::create_dir_all(dir)?;
        Ok(Store { dir: dir.to_path_buf() })
    }
    fn header_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.world.json"))
    }
    fn log_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.beats.jsonl"))
    }
    fn done_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.done"))
    }

    pub fn save_header(&self, h: &Header) -> std::io::Result<()> {
        let tmp = self.dir.join(format!(".{}.tmp", h.id));
        std::fs::write(&tmp, serde_json::to_vec_pretty(h)?)?;
        std::fs::rename(tmp, self.header_path(&h.id))
    }

    /// Appends one verified beat (flushed and synced before the next beat opens).
    pub fn append(&self, id: &str, r: &BeatRecord) -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.log_path(id))?;
        let mut line = serde_json::to_vec(&Line::from(r))?;
        line.push(b'\n');
        f.write_all(&line)?;
        f.sync_data()
    }

    fn pending_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.pending.json"))
    }

    /// H1 write-ahead: the open beat's validated intents (12 × `[code, arg]`), written atomically and synced **before**
    /// its commits go out. No salt or key: salts are derived from `ARENA_SALT_KEY`.
    pub fn save_pending(&self, id: &str, beat: u32, recs: &[[u8; 2]; 12]) -> std::io::Result<()> {
        let tmp = self.dir.join(format!(".{id}.pending.tmp"));
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&serde_json::to_vec(&serde_json::json!({"beat": beat, "intents": hex::encode(recs.concat())}))?)?;
            f.sync_data()?;
        }
        std::fs::rename(tmp, self.pending_path(id))
    }

    /// The write-ahead record, if any: (beat, intents).
    pub fn load_pending(&self, id: &str) -> Option<(u32, [[u8; 2]; 12])> {
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(self.pending_path(id)).ok()?).ok()?;
        let raw = hex::decode(v["intents"].as_str()?).ok()?;
        let beat = v["beat"].as_u64()? as u32;
        (raw.len() == 24).then(|| (beat, core::array::from_fn(|s| [raw[2 * s], raw[2 * s + 1]])))
    }

    pub fn mark_done(&self, id: &str) -> std::io::Result<()> {
        std::fs::write(self.done_path(id), b"done\n")
    }

    /// Worlds to resume: not marked done. A torn last line (crash mid-write) is dropped; the chain reconciles it.
    pub fn load_open(&self) -> Vec<(Header, Vec<BeatRecord>)> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return out };
        let mut names: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(".world.json")).collect();
        names.sort();
        for p in names {
            let Ok(h) = std::fs::read(&p).map_err(|_| ()).and_then(|b| serde_json::from_slice::<Header>(&b).map_err(|_| ())) else { continue };
            if self.done_path(&h.id).exists() {
                continue;
            }
            let text = std::fs::read_to_string(self.log_path(&h.id)).unwrap_or_default();
            let mut log = Vec::new();
            for l in text.lines() {
                match serde_json::from_str::<Line>(l).ok().and_then(|x| x.record()) {
                    Some(r) if r.beat as usize == log.len() => log.push(r),
                    // an amendment of the last beat (a restore found the chain World differs): it replaces it
                    Some(r) if r.beat as usize + 1 == log.len() && r.reload.is_some() => *log.last_mut().unwrap() = r,
                    _ => break,
                }
            }
            out.push((h, log));
        }
        out
    }
}
