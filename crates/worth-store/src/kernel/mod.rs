//! The verified decisions every storage path goes through: the page-slot
//! generation fence, root pins, the reclamation plan validator, the ordered
//! WAL segment chain, the bounded CLOCK hand and the WAL frame scan.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-store/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proofs erased. `python3 tools/verus/kernel_suite.py mutants store` checks
//! that breaking a body makes the proof fail.

#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod clock_probe;
mod generation_guard;
mod journal_chunks;
mod pin_table;
mod pin_transitions;
mod reclamation;
mod wal_scan;

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}

pub(crate) use clock_probe::{clock_probe, ClockEntry};
pub(crate) use generation_guard::{
    can_admit_for_reuse, frame_lookup_matches, GuardIdentity, GuardRange, ReuseBarrier,
};
pub(crate) use journal_chunks::{retirable_segments, segments_ascend};
pub(crate) use pin_table::{PinLifecycleState, PinTableKernel, PinTransitionError};
pub(crate) use reclamation::{
    budget_admits, plan_reclaim_intent, ReachSpan, ReclaimBudget, ReclaimCoverage, ReclaimVerdict,
};
pub(crate) use wal_scan::{frame_spans, FRAME_HEADER_BYTES, MAX_FRAME_PAYLOAD};
