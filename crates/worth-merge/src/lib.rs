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
//! use worth_merge::{reconcile_field, FieldOutcome, FieldSides, MergePlan, MergePolicy, Versions};
//!
//! // Two branches ship 20 and 15 units from a stock of 100, including 5 shared units.
//! let stock = FieldSides {
//!     counts: Versions { base: 100, target: 80, source: 85 },
//!     overlap: -5,
//!     minimum: 0,
//!     maximum: i64::MAX,
//!     ..FieldSides::default()
//! };
//! let merged = reconcile_field(MergePolicy::MonotonicCounter, &stock);
//! assert_eq!(merged, FieldOutcome::Count(70));
//!
//! let (base, target, source) = (CommitId::from_bytes([0; 32]), CommitId::from_bytes([1; 32]), CommitId::from_bytes([2; 32]));
//! let mut plan = MergePlan::new(target, source, &[base]);
//! plan.resolve(b"stock", &70i64.to_le_bytes()).unwrap();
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
    reconcile_field, reconcile_lww, reconcile_prefer_richer, shared_weight, CustodyVerdict,
    FieldOutcome, FieldPresence, FieldSides, LwwWrite, MergePolicy, NamingVerdict, RicherOutcome,
    SetEntry, Versions, Winner,
};
pub use error::Error;
pub use history::{
    exclusive_commits, maximal_common_ancestors, merge_advance, successor_generation,
    ExclusiveCommits, MergeAdvance, MergeBases, RetainedCommit, RetainedHistory,
    FRONTIER_ENTRY_BYTES,
};
#[cfg(not(verus_keep_ghost))]
pub use plan::{ApprovalDigest, MergePlan};
