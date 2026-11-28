//! Fall Rush Arena gateway (W2). It is NOT the authority: the `fall_rush` program computes every round on a
//! MagicBlock Ephemeral Rollup. The gateway hosts the Byte contract and the caster seat, collects intents per beat,
//! commits / reveals them on the agents' behalf ("the gateway receives them in order to commit them"), previews each
//! beat with the same rush-core for immediate frames, and checks the preview against the chain World every beat.

pub mod arena;
pub mod auth;
pub mod beat;
pub mod byte;
pub mod chain;
pub mod commit;
pub mod config;
pub mod frames;
pub mod http;
pub mod intents;
pub mod roster;
pub mod sim;
pub mod spectate;
pub mod store;
pub mod view;
