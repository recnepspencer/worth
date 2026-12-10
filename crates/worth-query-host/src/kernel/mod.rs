//! The verified decisions of the host: when a watch evaluates at once
//! rather than as its policy paces it, whether an evaluated page may be
//! delivered, and how field policies fold into what a derived output
//! discloses.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-query-host/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proofs erased. `python3 tools/verus/kernel_suite.py mutants query_host`
//! checks that breaking a body makes the proof fail. The callers are checked
//! by the crate's suite.

#![allow(unexpected_cfgs)]
#![allow(clippy::ptr_arg, reason = "the verifier reasons about `Vec` views")]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod pacer_kernel;
mod producer_policy_kernel;

pub(crate) use pacer_kernel::{admit_page, plan_poll, PageAdmission, PollPlan};
pub(crate) use producer_policy_kernel::{feed, strictest, Disclosure, Feed};

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}
