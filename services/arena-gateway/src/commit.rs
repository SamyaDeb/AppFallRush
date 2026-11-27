//! Intent commitments and per-seat, per-beat salts (W2-0, W2-D-03, W2-D-04).
//!
//! The commitment is **frozen by W3**: `docs/arena/interfaces/program-gated.md` v1 §3 (111 bytes, all fixed width):
//!
//! ```text
//! commit = sha256( "fallrush-arena-intent-v1" ‖ arena[32] ‖ match[32] ‖ slot u8 ‖ beat u32 LE ‖ code u8 ‖ arg i8 ‖ salt[16] )
//! ```
//!
//! The salt is the gateway's choice (W2-D-04): a keyed PRF, so nothing secret is stored before the reveal and a
//! restart can still reveal. HMAC-SHA256 under a 256-bit key held only in the environment is a standard
//! deterministic CSPRNG construction (as HMAC-DRBG); its outputs are unpredictable without the key, which is what
//! program-gated.md §3 asks of the salt ("random, secret until reveal"). After the reveal the salt is public.
//!
//! ```text
//! salt = HMAC-SHA256( ARENA_SALT_KEY, "fallrush-arena-salt-v1" ‖ arena[32] ‖ match[32] ‖ slot u8 ‖ beat u32 LE )[..16]
//! ```

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

pub const COMMIT_DOMAIN: &[u8] = b"fallrush-arena-intent-v1";
pub const SALT_DOMAIN: &[u8] = b"fallrush-arena-salt-v1";

/// A match as the chain names it: the Arena PDA and the Match PDA (both are in the commitment).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MatchKeys {
    pub arena: [u8; 32],
    pub match_: [u8; 32],
}

/// The salt key. Never printed: `Debug` is redacted, there is no `Display` and no serde.
pub struct SaltKey([u8; 32]);

impl SaltKey {
    /// From the env var's value: 64 hex chars (32 bytes). Anything else is refused (the value is never echoed).
    pub fn from_hex(s: &str) -> Result<SaltKey, &'static str> {
        let v = hex::decode(s.trim()).map_err(|_| "ARENA_SALT_KEY must be 64 hex characters")?;
        let k: [u8; 32] = v.try_into().map_err(|_| "ARENA_SALT_KEY must be 64 hex characters")?;
        Ok(SaltKey(k))
    }
    /// Reads `ARENA_SALT_KEY`.
    pub fn from_env() -> Result<SaltKey, &'static str> {
        let v = std::env::var("ARENA_SALT_KEY").map_err(|_| "ARENA_SALT_KEY is not set")?;
        SaltKey::from_hex(&v)
    }
    /// Tests only: a fixed key.
    pub fn for_tests(b: u8) -> SaltKey {
        SaltKey([b; 32])
    }

    pub fn salt(&self, m: &MatchKeys, slot: u8, beat: u32) -> [u8; 16] {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.0).expect("any key length");
        mac.update(SALT_DOMAIN);
        mac.update(&m.arena);
        mac.update(&m.match_);
        mac.update(&[slot]);
        mac.update(&beat.to_le_bytes());
        let out = mac.finalize().into_bytes();
        let mut s = [0u8; 16];
        s.copy_from_slice(&out[..16]);
        s
    }
}

impl core::fmt::Debug for SaltKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SaltKey(***)")
    }
}

/// The commitment over one seat's 2-byte intent record for one beat.
pub fn commitment(m: &MatchKeys, slot: u8, beat: u32, rec: [u8; 2], salt: &[u8; 16]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(COMMIT_DOMAIN);
    h.update(m.arena);
    h.update(m.match_);
    h.update([slot]);
    h.update(beat.to_le_bytes());
    h.update(rec);
    h.update(salt);
    h.finalize().into()
}

/// Does `(rec, salt)` open `c`?
pub fn opens(c: &[u8; 32], m: &MatchKeys, slot: u8, beat: u32, rec: [u8; 2], salt: &[u8; 16]) -> bool {
    commitment(m, slot, beat, rec, salt) == *c
}
