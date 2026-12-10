//! The verified decisions of the relational spine: whether a deletion set is
//! closed under the owned-cascade and delete rules, whether a prepared delta
//! is admitted under the writer fence, whether two deltas are disjoint, and
//! the O(V + E) mint order of a naming batch.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-relational/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proof erased. The callers are checked by the crate's suite.

#![allow(unexpected_cfgs)]
#![allow(clippy::ptr_arg, reason = "the verifier reasons about `Vec` views")]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod admission;
mod cascade;
mod mint_order;

pub(crate) use admission::{admit_commit, disjoint_deltas, Dependency, Verdict};
pub(crate) use cascade::{admit_cascade, CascadeEdge, EdgeRule};
pub(crate) use mint_order::{check_order, kahn, MAX_BATCH};

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}
