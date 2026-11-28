//! rush-core for the browser: a C-ABI `cdylib` for `wasm32-unknown-unknown` (no wasm-bindgen). See `abi.rs`.
#![allow(clippy::missing_safety_doc)]
include!("abi.rs");

/// The agent-skill harness exports (`skills/fall-rush-agent/`): never in the shipped rush_core.wasm.
#[cfg(feature = "skill")]
mod skill;
