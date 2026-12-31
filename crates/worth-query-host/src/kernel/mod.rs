//! The verified decisions of the host: when a watch evaluates at once
//! rather than as its policy paces it, and whether an evaluated page may be
//! delivered, and when a durable review belongs to the current session.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-query-host/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proofs erased. `python3 tools/verus/kernel_suite.py mutants query_host`
//! checks that breaking a body makes the proof fail. The callers are checked
//! by the crate's suite.

#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod child_cutoff;
pub(crate) use child_cutoff::{child_cutoff, covers_answer, retain_answer, Cut, Retention};
mod display;
pub(crate) use display::{can_carry, can_serve, same_question};
mod fold;
pub(crate) use fold::{fold_installed, fold_notify, fold_save};
mod frozen;
mod pacer_kernel;
mod platform_record;
pub(crate) use platform_record::admit_platform_record_write;
mod review;
pub(crate) use frozen::member_guard;
pub(crate) use review::admit_review;

pub(crate) use pacer_kernel::{admit_page, plan_poll, PageAdmission, PollPlan};

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}

verus_fn! {
    /// A graph read needs the exact operation in this reader's catalog
    /// and a type matching the registered declaration.
    pub(crate) fn graph_admitted(declared: bool, matches_type: bool) -> (allowed: bool);
    ensures {
        allowed <==> declared && matches_type,
    }
    body {
        declared && matches_type
    }
}

verus_fn! {
    /// A failed observation poisons this evaluation, including all scoped
    /// reborrows. A later success cannot repair a denied observation.
    pub(crate) fn read_refused(latched: bool, declared: bool, disclosed: bool, earlier: bool, strict: bool) -> (refused: bool);
    ensures {
        latched ==> refused,
        !refused <==> !latched && declared && disclosed && (!earlier || strict),
    }
    body {
        latched || !declared || !disclosed || (earlier && !strict)
    }
}

verus_fn! {
    /// An inline descent stays on the caller's stack. A helper can
    /// assume only the smaller of that allowance and its own.
    pub(crate) fn stack_room(inline: bool, available: u32, shallow: u32) -> (room: u32);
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

verus_fn! {
    /// Even a malformed manifest cannot authorize presence across witnesses.
    pub(crate) fn operation_admitted(listed: bool, witness: bool, presence: bool) -> (allowed: bool);
    ensures {
        witness && presence ==> !allowed,
        allowed <==> listed && (!witness || !presence),
    }
    body {
        listed && !(witness && presence)
    }
}
