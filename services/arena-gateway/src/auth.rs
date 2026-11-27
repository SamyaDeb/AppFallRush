//! Secrets and tokens (doc 04 §5, doc 12 §1; hard rule 4). Secret values are never printed: [`Secret`] has a redacted
//! `Debug`, no `Display`, no serde; comparisons are constant-time.

use hmac::{Hmac, Mac};
use sha2::Sha256;

#[derive(Clone)]
pub struct Secret(Vec<u8>);

impl Secret {
    /// From an env var; `None` when unset or empty. Shorter than 16 bytes is refused (the value is never echoed).
    pub fn from_env(name: &str) -> Result<Option<Secret>, String> {
        match std::env::var(name) {
            Ok(v) if !v.trim().is_empty() => {
                let v = v.trim().as_bytes().to_vec();
                if v.len() < 16 {
                    return Err(format!("{name} must be at least 16 characters"));
                }
                Ok(Some(Secret(v)))
            }
            _ => Ok(None),
        }
    }
    pub fn new(b: &[u8]) -> Secret {
        Secret(b.to_vec())
    }
    /// A fresh random secret (when an operator did not set one; good for one process lifetime only).
    pub fn random() -> Secret {
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).expect("OS RNG");
        Secret(hex::encode(b).into_bytes())
    }
    pub(crate) fn raw(&self) -> &[u8] {
        &self.0
    }
    /// Constant-time equality with a presented value.
    pub fn matches(&self, presented: &str) -> bool {
        let p = presented.as_bytes();
        if p.len() != self.0.len() {
            return false;
        }
        p.iter().zip(&self.0).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
    }
    fn mac(&self, msg: &[u8]) -> [u8; 32] {
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&self.0).expect("any key length");
        m.update(b"fallrush-arena-apikey-v1");
        m.update(msg);
        m.finalize().into_bytes().into()
    }
}

impl core::fmt::Debug for Secret {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// What an `apiKey` grants: one run (`rid`) in one world, until `exp` (unix seconds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub rid: String,
    pub world: String,
    pub exp: u64,
}

pub fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// `apiKey` = `<rid>.<world>.<exp>.<hex hmac>` (ids are `[a-z0-9-]`, so `.` separates). HMAC-signed, valid 3 h
/// (doc 04 §5). Not a secret beyond its run: it only lets its holder act for that run.
pub fn issue(s: &Secret, g: &Grant) -> String {
    let body = format!("{}.{}.{}", g.rid, g.world, g.exp);
    format!("{body}.{}", hex::encode(s.mac(body.as_bytes())))
}

pub fn verify(s: &Secret, key: &str, now: u64) -> Option<Grant> {
    let (body, mac) = key.rsplit_once('.')?;
    let want = hex::encode(s.mac(body.as_bytes()));
    if !Secret(want.into_bytes()).matches(mac) {
        return None;
    }
    let mut it = body.split('.');
    let (rid, world, exp) = (it.next()?, it.next()?, it.next()?.parse::<u64>().ok()?);
    if it.next().is_some() || exp < now {
        return None;
    }
    Some(Grant { rid: rid.into(), world: world.into(), exp })
}

/// `Authorization: Bearer <x>` → `x`.
pub fn bearer(h: &axum::http::HeaderMap) -> Option<&str> {
    h.get(axum::http::header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(str::trim)
}

/// Random lowercase hex id with a prefix (`w-…`, `r-…`).
pub fn new_id(prefix: &str) -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("OS RNG");
    format!("{prefix}-{}", hex::encode(b))
}

/// Base58 (Bitcoin alphabet), for Solana account keys in views.
pub fn bs58(b: &[u8]) -> String {
    const A: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let zeros = b.iter().take_while(|x| **x == 0).count();
    let mut digits: Vec<u8> = Vec::new();
    for &byte in b {
        let mut carry = byte as u32;
        for d in digits.iter_mut() {
            carry += (*d as u32) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut s = String::with_capacity(zeros + digits.len());
    s.extend(std::iter::repeat_n('1', zeros));
    s.extend(digits.iter().rev().map(|d| A[*d as usize] as char));
    s
}

/// Base58 decode (Bitcoin alphabet); `None` on a bad character.
pub fn bs58_decode(s: &str) -> Option<Vec<u8>> {
    const A: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let zeros = s.bytes().take_while(|c| *c == b'1').count();
    let mut bytes: Vec<u8> = Vec::new();
    for c in s.bytes() {
        let mut carry = A.iter().position(|x| *x == c)? as u32;
        for b in bytes.iter_mut() {
            carry += (*b as u32) * 58;
            *b = (carry & 0xFF) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.push((carry & 0xFF) as u8);
            carry >>= 8;
        }
    }
    let mut out = vec![0u8; zeros];
    out.extend(bytes.iter().rev());
    Some(out)
}
