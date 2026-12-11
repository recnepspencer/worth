#![allow(
    clippy::manual_map,
    clippy::needless_bool,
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

mod canonical_bytes;
mod custody_gate;
mod naming;
mod reconciler;
mod signed_delta;

pub use custody_gate::{check_effect_rewind, CustodyVerdict};
pub use naming::{decide_naming, NamingVerdict};
pub use reconciler::{
    check_all_bases_agree, reconcile_additive_set, reconcile_counter, reconcile_field,
    reconcile_lww, reconcile_prefer_richer, ComparatorVerdict, ConcurrentRule, CounterEvent,
    CustomPolicyLaws, FieldOutcome, FieldPresence, FieldSides, LwwWrite, MergePolicy,
    RicherOutcome, SetEntry, TagPresence, Versions, Winner,
};
pub use signed_delta::{Sign, SignedDelta};
