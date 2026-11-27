//! Arena W3c: the Crown of an agent champion goes to the ArenaVault (program-gated.md v1.2 §12, A3 §10). Compiled only
//! with `--features arena`.
//!
//! - **Vault** = the PDA `["vault", arena]` of this program. It is never created and holds no data: it is only the
//!   Metaplex Core owner of agent Crowns and signs their transfer (`invoke_signed`). It lives on Solana, undelegated,
//!   is never committed, so it never meets MagicBlock's commit cap.
//! - **Record** = the Match itself. After `finalize_match_action` the Match is back on Solana, owned by this program,
//!   never re-delegated (`delegate_match` needs `Created`) and never closed. It already holds the champion, the Crown
//!   asset (`receipt.crown`) and, for an agent seat, the claim key in `receipt.wallets[slot]` (from `Arena.wallets`,
//!   written by `join_agent`). The Arena extension lives in `Receipt._reserved` (288 B, untouched by the live build):
//!   `[0..2]` agent_mask u16 LE · `[2]` xflags (VAULT 1, CLAIMED 2, BOUND 4 reserved, GATED 8) · `[4..36]` arena ·
//!   `[36..228]` id16 × 12 · `[228..288]` free (reserved for a later owner-signed binding / registry; never written).
//!   id16 = sha256("fallrush-arena-agent-v1" ‖ callsign)[..16], callsign 1–32 bytes of `[A-Za-z0-9_-]`.
//! - **Mint**: item `what = 13` of the Magic Action (and of the permissionless `mint_rewards` retry), 7 metas like the
//!   human Crown with the vault as owner. The human paths are unchanged.
//! - **Claim**: `claim_crown(callsign)` on Solana: an Ed25519 precompile instruction right before it, one signature
//!   by the claim key over a domain-separated message naming program, cluster, arena, match, asset, claimant and
//!   callsign; then a Core `TransferV1` signed by the vault; CLAIMED set. One claim per Match.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::solana_program::program::invoke_signed;

use crate::econ::{self, rflag, pda, ASSETS_SEED, CROWN_SEED, MPL_CORE, TREASURY_SEED};
use crate::errors::FallRushError;
use crate::gate::{self, ArenaError};
use crate::state::{Match, MatchStatus, Receipt};

pub const VAULT_SEED: &[u8] = b"vault";
/// `mint_rewards` / Magic Action item: the agent champion's Crown, owner = the ArenaVault.
pub const VAULT_WHAT: u8 = 13;
pub const AGENT_DOMAIN: &[u8] = b"fallrush-arena-agent-v1";
pub const CLAIM_DOMAIN: &[u8; 23] = b"fallrush-arena-claim-v1";
/// The cluster byte of the claim message (compile-time: the localnet build vs the devnet build; no mainnet build).
#[cfg(feature = "localnet")]
pub const CLUSTER: u8 = 0;
#[cfg(not(feature = "localnet"))]
pub const CLUSTER: u8 = 1;
// A mainnet build (none exists; it needs Akash's OK) must use CLUSTER = 2 behind its own feature, so a devnet claim
// signature can never be replayed on mainnet.

pub const ED25519_PROGRAM: Pubkey = Pubkey::from_str_const("Ed25519SigVerify111111111111111111111111111");
pub const INSTRUCTIONS_SYSVAR: Pubkey = Pubkey::from_str_const("Sysvar1nstructions1111111111111111111111111");

// Receipt._reserved view
const X_AGENTS: usize = 0;
const X_FLAGS: usize = 2;
const X_ARENA: usize = 4;
const X_ID: usize = 36;
pub mod xflag {
    pub const VAULT: u8 = 1;
    pub const CLAIMED: u8 = 2;
    /// Reserved (CP-02): an owner-signed claim-key binding, if Akash adds one. Never set by this build.
    pub const BOUND: u8 = 4;
    /// Set by the gated start: both finalize paths then require a WRITTEN receipt for a Completed match (CP-02 (2)).
    pub const GATED: u8 = 8;
}
const X_FREE: usize = X_ID + 16 * 12;
const _: () = assert!(X_FREE == 228);
const _: () = assert!(X_ID + 16 * 12 <= 288);

pub fn agent_mask(r: &Receipt) -> u16 {
    u16::from_le_bytes([r._reserved[X_AGENTS], r._reserved[X_AGENTS + 1]])
}
pub fn xflags(r: &Receipt) -> u8 {
    r._reserved[X_FLAGS]
}
pub fn arena_of(r: &Receipt) -> Pubkey {
    Pubkey::new_from_array(r._reserved[X_ARENA..X_ARENA + 32].try_into().unwrap())
}
pub fn id16(r: &Receipt, slot: usize) -> [u8; 16] {
    r._reserved[X_ID + 16 * slot..X_ID + 16 * slot + 16].try_into().unwrap()
}
pub fn vault_of(arena: &Pubkey) -> (Pubkey, u8) {
    pda(&[VAULT_SEED, arena.as_ref()])
}

/// A callsign: 1–32 bytes of `[A-Za-z0-9_-]`, zero-padded to 32. Returns its length.
pub fn callsign_len(c: &[u8; 32]) -> Result<usize> {
    let n = c.iter().position(|&b| b == 0).unwrap_or(32);
    require!(n >= 1, ArenaError::GateBadArg);
    require!(c[..n].iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'), ArenaError::GateBadArg);
    require!(c[n..].iter().all(|&b| b == 0), ArenaError::GateBadArg);
    Ok(n)
}
pub fn agent_id16(c: &[u8; 32], n: usize) -> [u8; 16] {
    solana_sha256_hasher::hashv(&[AGENT_DOMAIN, &c[..n]]).to_bytes()[..16].try_into().unwrap()
}

/// `join_agent` (v1.2): the agent's identity hash into this match's receipt extension (the Match is in Lobby on the
/// rollup; `open_lobby` pointed the arena at it). A zero callsign = no identity (and, with no claim key, no Crown).
pub fn on_join(m: &mut Match, slot: usize, wallet: &Pubkey, callsign: &[u8; 32]) -> Result<()> {
    require!(matches!(m.status, MatchStatus::Dealt | MatchStatus::Created | MatchStatus::Dealing), FallRushError::InvalidStatus);
    let none = callsign.iter().all(|&b| b == 0);
    // CP-02 (1): a claim key needs a callsign (claim_crown checks id16), so no Crown is ever owed that nobody can claim
    require!(!(none && *wallet != Pubkey::default()), ArenaError::GateBadArg);
    let id = if none { [0u8; 16] } else { agent_id16(callsign, callsign_len(callsign)?) };
    m.receipt._reserved[X_ID + 16 * slot..X_ID + 16 * slot + 16].copy_from_slice(&id);
    Ok(())
}

/// `write_receipt` (arena build, after the live code): on a gated arena record agent_mask + arena, and when the
/// champion is an agent seat with a claim key, owe its Crown to the vault (VAULT) instead of no Crown (NO_CROWN).
pub fn on_receipt(m: &mut Match, arena_info: &AccountInfo) {
    let Some(g) = gate::read_gate(arena_info) else { return };
    if g.gate_mode != gate::mode::GATED {
        return;
    }
    let r = &mut m.receipt;
    r._reserved[X_AGENTS..X_AGENTS + 2].copy_from_slice(&g.agent_mask.to_le_bytes());
    r._reserved[X_ARENA..X_ARENA + 32].copy_from_slice(arena_info.key.as_ref());
    let c = m.champion_slot as usize;
    // CP-02 (1): VAULT only with both a claim key and an identity (else nobody could claim it: NO_CROWN stays)
    if m.status == MatchStatus::Completed && c < 12 && g.agent_mask >> c & 1 == 1 && r.wallets[c] != Pubkey::default() && id16(r, c) != [0u8; 16] {
        r.flags &= !rflag::NO_CROWN;
        r._reserved[X_FLAGS] |= xflag::VAULT;
    }
}

/// The gated start (gate.rs `start_gated_match`): mark the match GATED in the receipt extension (Match.flags has no
/// free bit: 0 unranked, 1–4 rounds, 5 SIM_STARTED, 6 FINAL_MODE, 7 ECON).
pub fn on_gated_start(m: &mut Match) {
    m.receipt._reserved[X_FLAGS] |= xflag::GATED;
}

/// Review M2: a gated match starts only on an arena whose econ accounts exist (the DropQueue + 5 Markets that
/// `write_receipt` reads), else a Completed match could never get its receipt and so never finalize (CP-02 (2); and
/// `abort_match` refuses a Completed match). remaining_accounts of the gated start: `drop_queue, market_0 … market_4`.
pub fn require_econ(arena_info: &AccountInfo, id: u8, rem: &[AccountInfo]) -> Result<()> {
    require!(rem.len() >= 1 + econ::MARKETS, ArenaError::BadDropQueue);
    keq!(rem[0].key(), pda(&[econ::DROPQ_SEED, arena_info.key.as_ref()]).0, ArenaError::BadDropQueue);
    require!(crate::sim::zero_copy_ref::<econ::DropQueue>(&rem[0]).is_some_and(|d| d.arena == arena_info.key()), ArenaError::BadDropQueue);
    let mut k = 0;
    while k < econ::MARKETS {
        let info = &rem[1 + k];
        keq!(info.key(), pda(&[econ::MARKET_SEED, &[id], &[k as u8]]).0, ArenaError::BadDropQueue);
        require!(crate::sim::zero_copy_ref::<econ::Market>(info).is_some_and(|x| x.arena == arena_info.key()), ArenaError::BadDropQueue);
        k += 1;
    }
    Ok(())
}

/// CP-02 (2): a Completed gated match finalizes only with its receipt (else its Crown would never be owed).
pub fn require_receipt(m: &Match) -> Result<()> {
    if m.receipt._reserved[X_FLAGS] & xflag::GATED != 0 && m.status == MatchStatus::Completed {
        require!(m.receipt.flags & rflag::WRITTEN != 0, FallRushError::ReceiptNotReady);
    }
    Ok(())
}

/// `finalize_match_action` (arena build): append the vault Crown item (7 metas, owner = the vault).
pub fn action_item(m: &Match, mk: &Pubkey, whats: &mut Vec<u8>, metas: &mut Vec<(Pubkey, bool)>) {
    let f = m.receipt.flags;
    if m.status != MatchStatus::Completed || f & rflag::WRITTEN == 0 || f & rflag::CROWN != 0 || xflags(&m.receipt) & xflag::VAULT == 0 {
        return;
    }
    if whats.len() >= econ::ACTION_MAX_ITEMS {
        return; // the keeper's mint_rewards(13) retry mints it
    }
    whats.push(VAULT_WHAT);
    let (tre, assets) = (pda(&[TREASURY_SEED]).0, pda(&[ASSETS_SEED]).0);
    let crown = pda(&[CROWN_SEED, mk.as_ref()]).0;
    let vault = vault_of(&arena_of(&m.receipt)).0;
    metas.extend_from_slice(&[(*mk, true), (crown, true), (vault, false), (tre, true), (assets, false), (MPL_CORE, false), (anchor_lang::solana_program::system_program::ID, false)]);
}

/// Extra Magic Action CU for the vault Crown item (CP-02 (3)): `mint_rewards(13)` measured 82,011 CU in LiteSVM
/// (8 Core attributes vs the human Crown's 6; `tests/gated.rs` `w3c_agent_crown_to_the_vault_and_claim`), against the
/// action's 110,000 per item; +30,000 makes item 13's budget 140,000 (≈ 1.7× the measurement).
pub fn action_extra_cu(whats: &[u8]) -> u32 {
    if whats.contains(&VAULT_WHAT) { 30_000 } else { 0 }
}

/// `still_owed(13)`: every pre-check of `mint_vault_crown`, so the Magic Action never fails on this item.
pub fn still_owed<'info>(part: &'info [AccountInfo<'info>]) -> bool {
    let Ok(m) = econ::load_match(&part[0]) else { return false };
    let f = m.receipt.flags;
    if f & rflag::WRITTEN == 0 || m.status != MatchStatus::Completed || f & (rflag::CROWN | rflag::NO_CROWN) != 0 || xflags(&m.receipt) & xflag::VAULT == 0 {
        return false;
    }
    part[1].key() == pda(&[CROWN_SEED, part[0].key.as_ref()]).0
        && part[2].key() == vault_of(&arena_of(&m.receipt)).0
        && part[1].data_len() == 0
        // review L4: a pre-funded (system-owned, empty) Crown PDA is drained by mint_vault_crown, not a blocker
        && part[1].owner == &anchor_lang::solana_program::system_program::ID
        && part[3].lamports() >= 10_000_000
}

/// The vault Crown (`mint_rewards(13)`, Magic Action item 13): accounts as `mint_rewards` (match, asset, owner = the
/// vault, treasury, assets, Core, System).
pub fn mint_vault_crown<'info>(accs: &'info [AccountInfo<'info>]) -> Result<()> {
    let mi = econ::acc(accs, 0)?;
    let mut m = econ::load_match(mi)?;
    let mk = mi.key();
    let (asset, owner, treasury, assets_auth, core, system) = (econ::acc(accs, 1)?, econ::acc(accs, 2)?, econ::acc(accs, 3)?, econ::acc(accs, 4)?, econ::acc(accs, 5)?, econ::acc(accs, 6)?);
    keq!(core.key(), MPL_CORE, FallRushError::Unauthorized);
    let f = m.receipt.flags;
    require!(f & rflag::WRITTEN != 0 && m.status == MatchStatus::Completed, FallRushError::ReceiptNotReady);
    require!(f & (rflag::CROWN | rflag::NO_CROWN) == 0 && xflags(&m.receipt) & xflag::VAULT != 0, FallRushError::NothingToMint);
    keq!(owner.key(), vault_of(&arena_of(&m.receipt)).0, FallRushError::Unauthorized);
    let (asset_pda, ab) = pda(&[CROWN_SEED, mk.as_ref()]);
    keq!(asset_pda, asset.key(), FallRushError::Unauthorized);
    let (tk, tb) = pda(&[TREASURY_SEED]);
    keq!(tk, treasury.key(), FallRushError::Unauthorized);
    keq!(pda(&[ASSETS_SEED]).0, assets_auth.key(), FallRushError::Unauthorized);
    let (mut b1, mut b2, mut b3, mut b4, mut b5) = ([0u8; 16], [0u8; 44], [0u8; 3], [0u8; 3], [0u8; 33]);
    let id8 = econ::hex_into(&m.match_id[..8], &mut b1);
    let mpda = econ::b58_into(&mk.to_bytes(), &mut b2);
    let players = econ::dec_into(m.player_count, &mut b3);
    let rounds = econ::dec_into(m.current_round, &mut b4);
    let agent = econ::hex_into(&id16(&m.receipt, m.champion_slot as usize), &mut b5);
    let abs = [ab];
    let tbs = [tb];
    let crown_seeds: [&[u8]; 3] = [CROWN_SEED, mk.as_ref(), &abs];
    let tre_seeds: [&[u8]; 2] = [TREASURY_SEED, &tbs];
    // review L4: anyone can send lamports to the Crown PDA before it exists, and Core's create would then fail
    // ("account already in use"). The PDA is ours to sign for: move its lamports to the treasury first.
    if asset.lamports() > 0 && asset.data_len() == 0 && asset.owner == &anchor_lang::solana_program::system_program::ID {
        let lam = asset.lamports();
        anchor_lang::solana_program::program::invoke_signed(
            &anchor_lang::solana_program::system_instruction::transfer(asset.key, treasury.key, lam),
            &[asset.clone(), treasury.clone(), system.clone()],
            &[&crown_seeds],
        )?;
    }
    econ::core_create(asset, treasury, owner, assets_auth, system, core, "Fall Rush Crown Capsule", "data:application/json,{\"name\":\"Fall Rush Crown Capsule\"}",
        &[("match", id8), ("matchPda", mpda), ("season", "0"), ("rounds", rounds), ("players", players), ("finalOnChain", "true"), ("agent", agent), ("vault", "true")], &[&crown_seeds, &tre_seeds])?;
    m.receipt.flags |= rflag::CROWN;
    m.receipt.crown = asset_pda;
    m.exit(&crate::ID)
}

// ------------------------------------------------------------------ claim_crown

/// The exact message the claim key signs (v1.2 §12).
pub fn claim_message(arena: &Pubkey, match_key: &Pubkey, asset: &Pubkey, claimant: &Pubkey, callsign: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(23 + 32 + 1 + 32 * 4 + 1 + callsign.len());
    v.extend_from_slice(CLAIM_DOMAIN);
    v.extend_from_slice(crate::ID.as_ref());
    v.push(CLUSTER);
    v.extend_from_slice(arena.as_ref());
    v.extend_from_slice(match_key.as_ref());
    v.extend_from_slice(asset.as_ref());
    v.extend_from_slice(claimant.as_ref());
    v.push(callsign.len() as u8);
    v.extend_from_slice(callsign);
    v
}

fn rd16(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?]) as usize)
}

/// (program id, data) of instruction `idx` in the instructions sysvar (layout: u16 count, u16 offsets[count], each
/// instruction: u16 accounts, 33 B per account, program id 32, u16 data length, data; current index = last 2 bytes).
fn sysvar_ix(d: &[u8], idx: usize) -> Option<(Pubkey, &[u8])> {
    let n = rd16(d, 0)?;
    if idx >= n {
        return None;
    }
    let mut o = rd16(d, 2 + 2 * idx)?;
    let na = rd16(d, o)?;
    o += 2 + 33 * na;
    let pid = Pubkey::new_from_array(d.get(o..o + 32)?.try_into().ok()?);
    o += 32;
    let len = rd16(d, o)?;
    Some((pid, d.get(o + 2..o + 2 + len)?))
}

/// The previous instruction is the Ed25519 precompile with exactly one signature whose public key, signature and
/// message all sit inside that instruction (indexes u16::MAX), the key = `key` and the message = `msg` exactly.
pub fn verify_ed25519_before(ix_sysvar: &AccountInfo, key: &Pubkey, msg: &[u8]) -> Result<()> {
    keq!(ix_sysvar.key(), INSTRUCTIONS_SYSVAR, ArenaError::BadClaim);
    let d = ix_sysvar.try_borrow_data()?;
    require!(d.len() >= 2, ArenaError::BadClaim);
    let cur = u16::from_le_bytes([d[d.len() - 2], d[d.len() - 1]]) as usize;
    require!(cur >= 1, ArenaError::BadClaim);
    let (pid, data) = sysvar_ix(&d, cur - 1).ok_or(error!(ArenaError::BadClaim))?;
    keq!(pid, ED25519_PROGRAM, ArenaError::BadClaim);
    require!(data.len() >= 16 && data[0] == 1, ArenaError::BadClaim);
    let f = |i: usize| rd16(data, 2 + 2 * i).ok_or(error!(ArenaError::BadClaim));
    let (sig_off, sig_ix, pk_off, pk_ix, msg_off, msg_len, msg_ix) = (f(0)?, f(1)?, f(2)?, f(3)?, f(4)?, f(5)?, f(6)?);
    require!(sig_ix == 0xFFFF && pk_ix == 0xFFFF && msg_ix == 0xFFFF, ArenaError::BadClaim);
    require!(sig_off + 64 <= data.len(), ArenaError::BadClaim);
    let pk = data.get(pk_off..pk_off + 32).ok_or(error!(ArenaError::BadClaim))?;
    require!(pk == key.as_ref(), ArenaError::BadClaim);
    let m = data.get(msg_off..msg_off + msg_len).ok_or(error!(ArenaError::BadClaim))?;
    require!(m == msg, ArenaError::BadClaim);
    Ok(())
}

/// `claim_crown(callsign)`: the champion agent's claim key moves the vault Crown to `claimant`.
pub fn claim_crown(ctx: Context<crate::ClaimCrown>, callsign: [u8; 32]) -> Result<()> {
    let n = callsign_len(&callsign)?;
    let mk = ctx.accounts.match_account.key();
    let claimant = ctx.accounts.claimant.key();
    let (arena, slot) = {
        let m = &ctx.accounts.match_account;
        let r = &m.receipt;
        require!(m.status == MatchStatus::Completed && r.flags & rflag::CROWN != 0 && xflags(r) & xflag::VAULT != 0, ArenaError::BadClaim);
        require!(xflags(r) & xflag::CLAIMED == 0, ArenaError::AlreadyClaimed);
        let c = m.champion_slot as usize;
        require!(c < 12, ArenaError::BadClaim);
        keq!(ctx.accounts.asset.key(), r.crown, ArenaError::BadClaim);
        require!(id16(r, c) == agent_id16(&callsign, n), ArenaError::BadClaim);
        (arena_of(r), c)
    };
    let claim_key = ctx.accounts.match_account.receipt.wallets[slot];
    require!(claim_key != Pubkey::default(), ArenaError::BadClaim);
    let (vk, vb) = vault_of(&arena);
    keq!(ctx.accounts.vault.key(), vk, ArenaError::BadClaim);
    let msg = claim_message(&arena, &mk, &ctx.accounts.asset.key(), &claimant, &callsign[..n]);
    verify_ed25519_before(&ctx.accounts.instructions.to_account_info(), &claim_key, &msg)?;
    // Metaplex Core TransferV1 (discriminator 14, compression_proof: None), the vault signs as the owner
    let ix = Instruction {
        program_id: MPL_CORE,
        accounts: vec![
            AccountMeta::new(ctx.accounts.asset.key(), false),
            AccountMeta::new_readonly(MPL_CORE, false), // collection: none
            AccountMeta::new(claimant, true),            // payer
            AccountMeta::new_readonly(vk, true),         // authority = the owner (vault)
            AccountMeta::new_readonly(claimant, false), // new owner
            AccountMeta::new_readonly(ctx.accounts.system_program.key(), false),
            AccountMeta::new_readonly(MPL_CORE, false), // log wrapper: none
        ],
        data: vec![14, 0],
    };
    let vbs = [vb];
    let seeds: [&[u8]; 3] = [VAULT_SEED, arena.as_ref(), &vbs];
    invoke_signed(
        &ix,
        &[ctx.accounts.asset.to_account_info(), ctx.accounts.claimant.to_account_info(), ctx.accounts.vault.to_account_info(), ctx.accounts.system_program.to_account_info(), ctx.accounts.core.to_account_info()],
        &[&seeds],
    )?;
    ctx.accounts.match_account.receipt._reserved[X_FLAGS] |= xflag::CLAIMED;
    emit!(CrownClaimed { arena, match_account: mk, asset: ctx.accounts.asset.key(), slot: slot as u8, claimant });
    Ok(())
}

#[event]
pub struct CrownClaimed {
    pub arena: Pubkey,
    pub match_account: Pubkey,
    pub asset: Pubkey,
    pub slot: u8,
    pub claimant: Pubkey,
}
