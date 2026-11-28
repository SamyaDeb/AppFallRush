//! Crowd markets as the spectator sees them (`docs/arena/interfaces/markets.md` §3.1, §6): the `Market` account
//! decoder (same offsets as `tools/keeper/econ.ts` / `tools/arena-bridge/src/markets.ts` `decodeMarket`) and the
//! pari-mutuel odds. Read-only: the gateway never places, settles or prices anything; the program does.

use rush_core::world::MAX_PLAYERS;

/// `Market` account offsets (8-byte Anchor discriminator included).
pub mod off {
    pub const MATCH: usize = 8;
    pub const POOL: usize = 72;
    pub const WINNING_STAKE: usize = 80;
    pub const STAKE: usize = 104;
    pub const WINNERS: usize = 200;
    pub const KIND: usize = 203;
    pub const ROUND: usize = 204;
    pub const STATUS: usize = 205;
    pub const LABEL: usize = 206;
    pub const N_BETS: usize = 207;
    pub const REFUND: usize = 209;
    /// Bets start here; everything the spectator needs is before it.
    pub const BETS: usize = 216;
}

/// `Market.kind`.
pub mod kind {
    pub const CHAMPION: u8 = 0;
    pub const FINAL_WINNER: u8 = 1;
    pub const QUALIFY: u8 = 2;
}

/// `Market.status`.
pub mod status {
    pub const IDLE: u8 = 0;
    pub const OPEN: u8 = 1;
    pub const SETTLED: u8 = 2;
    pub const PAID: u8 = 3;
}

/// One Market, the fields the spectator shows (amounts in micro-RUSH: devnet test chips, no real-money value).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarketView {
    /// 0 Champion, 1 FinalWinner, 2..4 Qualify(1..3) (the PDA index).
    pub k: u8,
    pub match_account: [u8; 32],
    pub pool: u64,
    pub winning_stake: u64,
    pub stake: [u64; MAX_PLAYERS],
    pub winners: u16,
    pub kind: u8,
    pub round: u8,
    pub status: u8,
    pub label: u8,
    pub n_bets: u8,
    pub refund: u8,
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

impl MarketView {
    /// Decodes account data of Market `k`; `None` when it is too short.
    pub fn decode(k: u8, b: &[u8]) -> Option<MarketView> {
        if b.len() < off::BETS {
            return None;
        }
        Some(MarketView {
            k,
            match_account: b[off::MATCH..off::MATCH + 32].try_into().unwrap(),
            pool: u64_at(b, off::POOL),
            winning_stake: u64_at(b, off::WINNING_STAKE),
            stake: core::array::from_fn(|i| u64_at(b, off::STAKE + 8 * i)),
            winners: u16::from_le_bytes([b[off::WINNERS], b[off::WINNERS + 1]]),
            kind: b[off::KIND],
            round: b[off::ROUND],
            status: b[off::STATUS],
            label: b[off::LABEL],
            n_bets: b[off::N_BETS],
            refund: b[off::REFUND],
        })
    }

    /// The inverse of [`MarketView::decode`] (tests, the mock): a 216-byte head (no bet records).
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![0u8; off::BETS];
        b[off::MATCH..off::MATCH + 32].copy_from_slice(&self.match_account);
        b[off::POOL..off::POOL + 8].copy_from_slice(&self.pool.to_le_bytes());
        b[off::WINNING_STAKE..off::WINNING_STAKE + 8].copy_from_slice(&self.winning_stake.to_le_bytes());
        for (i, s) in self.stake.iter().enumerate() {
            b[off::STAKE + 8 * i..off::STAKE + 8 * i + 8].copy_from_slice(&s.to_le_bytes());
        }
        b[off::WINNERS..off::WINNERS + 2].copy_from_slice(&self.winners.to_le_bytes());
        b[off::KIND] = self.kind;
        b[off::ROUND] = self.round;
        b[off::STATUS] = self.status;
        b[off::LABEL] = self.label;
        b[off::N_BETS] = self.n_bets;
        b[off::REFUND] = self.refund;
        b
    }

    /// Pari-mutuel payout per staked unit if slot `o` wins (`pool / stake[o]`, 3 decimals, rounded down as the
    /// bridge's `odds`); `None` when nobody backs it. For Qualify markets it is only an estimate (several winners).
    pub fn odds(&self, o: usize) -> Option<f64> {
        let s = *self.stake.get(o)?;
        if s == 0 {
            return None;
        }
        Some(((self.pool as u128 * 1000) / s as u128) as f64 / 1000.0)
    }

    /// The wire name of the market (frames.md v1.1 `market.market`).
    pub fn name(&self) -> &'static str {
        match self.k {
            0 => "champion",
            1 => "final_winner",
            2 => "qualify_1",
            3 => "qualify_2",
            4 => "qualify_3",
            _ => "unknown",
        }
    }

    pub fn status_name(&self) -> &'static str {
        match self.status {
            status::IDLE => "idle",
            status::OPEN => "open",
            status::SETTLED => "settled",
            status::PAID => "paid",
            _ => "unknown",
        }
    }
}

/// One market of a `MarketsSettled` push (bridge-api v1.3; `status` `None` = the market was not this match's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarketSettled {
    pub k: u8,
    pub status: Option<u8>,
    pub label: u8,
    pub refund: u8,
    pub winners: u16,
    pub pool: u64,
    pub winning_stake: u64,
    pub bets: u32,
}
