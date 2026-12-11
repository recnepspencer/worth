#![cfg_attr(not(verus_keep_ghost), forbid(unsafe_code))]
#![allow(unexpected_cfgs)]

//! Three-way merge decisions and commit ancestry walks, proved by Verus.
//!
//! Every kernel is a pure function over values the caller read from retained
//! history: canonical bytes, event ranks and commit generations. Plain `cargo`
//! compiles the exact bodies `tools/verus/run_verus.py` proves; nothing here
//! reads, stores or publishes. [`MergePlan`] names a merge's resolutions by a
//! canonical digest.
//!
//! ```
//! use worth_id::CommitId;
//! use worth_merge::{reconcile_counter, CounterEvent, MergePlan, SignedDelta};
//!
//! // Two branches each ship from a stock of 100: one ships 20, the other 15.
//! let event = |event, weight: i64| CounterEvent { event, weight: SignedDelta::from_i64(weight) };
//! let merged = reconcile_counter(
//!     SignedDelta::from_i64(100),
//!     &vec![event(1, -20)],
//!     &vec![event(2, -15)],
//!     SignedDelta::from_i64(0),
//!     SignedDelta::from_i64(i64::MAX),
//! )
//! .unwrap();
//! assert_eq!(merged.to_i128(), Some(65));
//!
//! let (base, target, source) = (CommitId::from_bytes([0; 32]), CommitId::from_bytes([1; 32]), CommitId::from_bytes([2; 32]));
//! let mut plan = MergePlan::new(target, source, &[base]);
//! plan.resolve(b"stock", &65i64.to_le_bytes()).unwrap();
//! assert!(plan.resolve(b"stock", &0i64.to_le_bytes()).is_err());
//! ```

#[macro_use]
#[path = "../../../tools/verus/verus_macros.rs"]
mod verus_macros;
mod algebra;
mod error;
mod history;
#[cfg(not(verus_keep_ghost))]
mod plan;

pub use algebra::{
    check_all_bases_agree, check_effect_rewind, decide_naming, reconcile_additive_set,
    reconcile_counter, reconcile_field, reconcile_lww, reconcile_prefer_richer, ComparatorVerdict,
    ConcurrentRule, CounterEvent, CustodyVerdict, CustomPolicyLaws, FieldOutcome, FieldPresence,
    FieldSides, LwwWrite, MergePolicy, NamingVerdict, RicherOutcome, SetEntry, Sign, SignedDelta,
    TagPresence, Winner,
};
pub use error::Error;
pub use history::{
    exclusive_commits, maximal_common_ancestors, successor_generation, ExclusiveCommits,
    FirstParentFastForward, FirstParentRelation, MergeBases, RetainedCommit, RetainedHistory,
    FRONTIER_ENTRY_BYTES,
};
#[cfg(not(verus_keep_ghost))]
pub use plan::{MergePlan, MergePlanDigest};
