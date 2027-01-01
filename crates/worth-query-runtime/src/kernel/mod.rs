//! The verified decisions of the query runtime: when a watch evaluates at once
//! rather than as its policy paces it, whether an evaluated page may be
//! delivered, when a durable review belongs to the current session, platform
//! record admission, and RAII schedule claim admission and release.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-query-runtime/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proofs erased. `python3 tools/verus/kernel_suite.py mutants --kernels query_host`
//! checks that breaking a body makes the proof fail.

#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod child_cutoff;
pub use child_cutoff::{
    accept_flight, child_cutoff, covers_answer, replayable_leaf, retain_answer, Cut, Retention,
};
mod display;
pub(crate) mod plan_digest;
pub use display::{
    can_carry, can_serve, refusal_does_not_wedge, same_question, watch_retry, OfferDisposition,
};
mod fold;
pub use fold::{fold_notify, fold_save};
mod pacer_kernel;
mod platform_record;
pub use platform_record::admit_platform_record_write;
mod refusal_collapse;
pub(crate) use refusal_collapse::{collapse, Cause};
mod review;
pub use review::admit_review;
mod schedule_claim;
pub use schedule_claim::{admit_schedule_claim, release_schedule_claim};
mod batch_basis;
pub use batch_basis::batch_basis_join;
mod write_authority;
pub use write_authority::{
    admit_record_writer, admit_slot_write, admit_subaction, binds_actor, covers_attempt,
    covers_edit,
};

pub use pacer_kernel::{admit_page, plan_poll, PageAdmission, PollPlan};

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}

verus_fn! {
    /// An inline descent stays on the caller's stack. A helper can
    /// assume only the smaller of that allowance and its own.
    pub fn stack_room(inline: bool, available: u32, shallow: u32) -> (room: u32);
    ensures {
        inline ==> room == available,
        !inline ==> room <= shallow,
        room <= available,
        room == available || (!inline && room == shallow),
    }
    body {
        if inline || available < shallow { available } else { shallow }
    }
}
