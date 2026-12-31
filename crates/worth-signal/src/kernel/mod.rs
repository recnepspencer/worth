//! The verified arithmetic of the reactive kernel: how far an invalidation
//! reaches and what reaching it cost, when a recorded dependency still holds,
//! how a settled node's change stamps move, the bounded ring a delivery
//! window keeps, the mark counts and lazy log beside the dirty cone, and how
//! unlinking a reader keeps the dependent lists and their place index each
//! other's inverse.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-signal/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proof erased. The graph that calls them is checked by the crate's suite.

#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod check;
mod cone;
mod flags;
mod marks;
mod paged;
mod swap_remove;
mod window;

pub(crate) use check::{settle_stamps, still_holds, Check, Stamps};
pub(crate) use cone::{extend_cone, ConeFuel, MAX_NODES};
pub(crate) use flags::NodeFlags;
pub(crate) use marks::{
    any_marked, declare_mark, lazy_listed, log_bound, mark_step, LogBound, Mark, MarkCounts,
};
pub(crate) use paged::{Paged, PAGE, TABLE};
pub(crate) use swap_remove::swap_remove_plan;
pub(crate) use window::{ring_catchup, ring_new, ring_push, ring_slot, Ring};

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}

verus_fn! {
    /// A departing wait belongs to this exact flight and worker.
    pub(crate) fn unwait(same_flight: bool, same_worker: bool) -> (remove: bool);
    ensures {
        remove <==> same_flight && same_worker,
    }
    body { same_flight && same_worker }
}
