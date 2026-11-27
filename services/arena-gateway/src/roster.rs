//! Seats and how a match's 12 slots are filled (doc 04 §2–3, D-A1-1).
//!
//! The program's roster is always 12 slots. Agent seats (Byte, outside, house) are bot seats with `sf::AGENT`
//! (program-gated.md `join_agent`); `bot` seats are plain BotBrain. Labels are always shown (doc 12 §2): a bot is
//! never presented as an agent, and a house agent is never presented as an outside one.

use crate::config::SeatFill;
use rush_core::world::MAX_PLAYERS;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Kind {
    /// An agent through the Byte game contract.
    Byte,
    /// One of our LLM agents through the internal API (doc 07).
    House,
    /// BotBrain only (mixed rosters).
    Bot,
}

impl Kind {
    pub fn is_agent(self) -> bool {
        self != Kind::Bot
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    pub slot: u8,
    /// Public id: `byte-<hex>`, `house-<persona>[-n]`, `bot-<slot>`. Never a slot number alone, never a credential.
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

/// An agent that joined before the lobby closed.
#[derive(Clone, Debug)]
pub struct Joined {
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

fn title(p: &str) -> String {
    match p {
        "bolt" => "Bolt the Bully".into(),
        "nell" => "Nervous Nell".into(),
        "goblin" => "Goblin Greed".into(),
        "prof" => "The Professor".into(),
        "chaos" => "Captain Chaos".into(),
        _ => {
            let mut c = p.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        }
    }
}

/// The 12 seats: joined agents first (in join order), then house agents, then (mixed only) bots.
/// `Mixed`: house agents fill up to `min_agents`. `House`: house agents fill every seat.
pub fn fill(joined: &[Joined], policy: SeatFill, min_agents: u8, personas: &[String]) -> Vec<Seat> {
    let mut seats: Vec<Seat> = joined.iter().take(MAX_PLAYERS).enumerate().map(|(i, j)| Seat { slot: i as u8, id: j.id.clone(), name: j.name.clone(), kind: j.kind }).collect();
    let target_agents = match policy {
        SeatFill::House => MAX_PLAYERS,
        SeatFill::Mixed => (min_agents as usize).clamp(seats.len(), MAX_PLAYERS),
    };
    let mut n = 0usize;
    while seats.len() < target_agents && !personas.is_empty() {
        let p = &personas[n % personas.len()];
        let round = n / personas.len();
        let (id, name) = if round == 0 { (format!("house-{p}"), title(p)) } else { (format!("house-{p}-{}", round + 1), format!("{} {}", title(p), round + 1)) };
        if !seats.iter().any(|s| s.id == id) {
            seats.push(Seat { slot: seats.len() as u8, id, name, kind: Kind::House });
        }
        n += 1;
    }
    while seats.len() < MAX_PLAYERS {
        let slot = seats.len() as u8;
        seats.push(Seat { slot, id: format!("bot-{slot}"), name: format!("Bot {slot}"), kind: Kind::Bot });
    }
    seats
}

/// `agent_mask` of a seat list.
pub fn agent_mask(seats: &[Seat]) -> u16 {
    seats.iter().filter(|s| s.kind.is_agent()).fold(0, |m, s| m | 1 << s.slot)
}
