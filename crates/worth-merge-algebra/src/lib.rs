#![allow(unexpected_cfgs)]
#![allow(
    clippy::manual_map,
    clippy::match_like_matches_macro,
    clippy::ptr_arg,
    clippy::question_mark,
    reason = "the verifier specifies these bodies over Vec and explicit matches"
)]

//! What a three-way merge decides, as pure functions over canonical bytes and
//! event ranks.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them. Callers hand in values they
//! read from retained history; nothing here reads, stores or publishes.

#[macro_use]
mod macros;
mod canonical_bytes;
pub mod causal_recompute;
pub mod conditional_node_merge;
pub mod custody_gate;
pub mod disclosure;
pub mod lifecycle_resolution;
pub mod naming;
pub mod naming_replay;
pub mod rebac_merge_gate;
pub mod reconciler;
mod signed_delta;
pub mod structural_merge;

pub mod workflow;

pub use signed_delta::{Sign, SignedDelta};
