//! The verified decisions of budgeted work: how nested ceilings narrow, what
//! a settled prefix leaves and whether a spend fits it, how the ledger adds
//! without overflow, how leases conserve helpers, how stops latch, and the canonical
//! treap order and shape a reduction tree is built on.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-exec/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proofs erased. `python3 tools/verus/kernel_suite.py mutants exec` checks
//! that breaking a body makes the proof fail. The callers are checked by the
//! crate's suite.

#![allow(unexpected_cfgs)]
#![allow(clippy::ptr_arg, reason = "the verifier reasons about `Vec` views")]
#![allow(
    clippy::manual_map,
    reason = "the verifier reasons about matches, not closures"
)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod cartesian;
mod ceiling;
mod latch;
mod lease;
mod shape_step;
mod treap;

pub(crate) use cartesian::{cartesian, Shape};
pub(crate) use ceiling::{accrue, fits, fits_more, left_after, open_scope, tighter};
pub(crate) use latch::{latch, settle_stop};
pub(crate) use lease::reserve;
pub(crate) use treap::{outranks, subtree_len};

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}
