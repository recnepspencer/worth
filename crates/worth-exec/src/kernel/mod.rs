//! The verified decisions of budgeted work: how nested ceilings narrow, what
//! a settled prefix leaves and whether a spend fits it, how the ledger adds
//! without overflow, how leases conserve helpers and how stops latch.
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

mod ceiling;
mod latch;
mod lease;

pub(crate) use ceiling::{accrue, fits, fits_more, left_after, open_scope, tighter};
pub(crate) use latch::{adopt_peak, checkpoint_stop, first_stop, parallel_span, settle_stop};
pub(crate) use lease::{can_speculate_at, reserve, Batch};

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}

verus_fn! {
    /// A run can remain free only if it neither spent budget nor used
    /// an unpaid publication. Debt can spread but cannot disappear.
    pub(crate) fn owes(free: bool, used_debt: bool) -> (due: bool);
    ensures {
        !free ==> due,
        used_debt ==> due,
        free && !used_debt ==> !due,
    }
    body { !free || used_debt }
}
