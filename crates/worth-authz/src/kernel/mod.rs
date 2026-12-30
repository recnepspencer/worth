//! The verified decisions of authorization: how ability masks and tallies fold,
//! what composing an inherited tally from memoized parent closures is
//! charged against the traversal budget, what a visible row discloses of
//! each field, and how field policies fold into what a derived output
//! discloses.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-authz/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proofs erased. `python3 tools/verus/kernel_suite.py mutants authz` checks
//! that breaking a body makes the proof fail. The callers are checked by the
//! crate's suite.

#![allow(unexpected_cfgs)]
#![allow(clippy::ptr_arg, reason = "the verifier reasons about `Vec` views")]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod budget;
mod field;
mod policy_fold;
mod rights;
mod tally;

pub(crate) use budget::{charge, charge_root};
pub(crate) use field::{field_access, field_bits, field_view, FieldBits, FieldView};
pub use field::{FieldAccess, FieldPolicy};
pub(crate) use policy_fold::{
    declared_source, feed, producer_feed, relation_policy, strictest, Feed, PolicyFold,
};
pub use rights::AbilityId;
pub(crate) use rights::{
    holds_slot, mask_none, mask_union, mask_with_slot, Mask, DOMAIN_SLOTS, READ_BIT,
    READ_SENSITIVE_BIT, REVEAL_BIT,
};
pub(crate) use tally::{approval_holds, branch_row_share, quorum_tally, tally_union, Tally};

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}
