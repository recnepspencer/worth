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
mod macros;
mod algebra;
mod error;
mod history;
#[cfg(not(verus_keep_ghost))]
mod plan;

#[cfg(not(verus_keep_ghost))]
pub use algebra::selected_in_order;
pub use algebra::{
    admit_union_only, apply_directed_patch, carries_emergency_elevation, check_aftermath_rewind,
    check_aftermath_settled, check_all_bases_agree, check_effect_rewind,
    check_obligation_participant, check_outbound_dispatch_settled, check_predeclared,
    check_program_epoch, check_subject_reach, classify_visible, compensate_patch,
    compensating_events, compute_merge_footprint_delta, corresponding_key, counter_delta,
    decide_binding, decide_naming, decide_transition, detect_grant_mutation, discloses,
    history_accounts_for, patched_presence, preserve_parent_child_ownership, reconcile_active_arm,
    reconcile_counter, reconcile_field, reconcile_member, reject_emergency_elevation,
    resolve_modify_delete, retire_inactive_arm_projection, select_affected_outputs, shared_birth,
    unreached_subjects, validate_restorations, verify_causal_read_set_currency, ComparatorVerdict,
    Compensation, ConcurrentRule, CounterEvent, CustodyVerdict, CustomPolicyLaws, Disclosure,
    FieldOutcome, FieldSides, FootprintDelta, GrantStanding, KeyedCandidate, LifecycleEdit,
    MemberOutcome, MergePolicy, NamingVerdict, PatchedCount, PatchedTag, ProgramEpoch, Sign,
    SignedDelta, SubjectReach, TagPresence, VisibleAnswer,
};
pub use error::Error;
pub use history::{
    admit_merge, exclusive_commits, joined_jump, maximal_common_ancestors, select_parent,
    successor_generation, CommitParentEdge, ExclusiveCommits, FirstParentFastForward,
    FirstParentRelation, MergeBases, MergeClaim, MergeOrdinals, RetainedCommit, RetainedHistory,
    FRONTIER_ENTRY_BYTES,
};
#[cfg(not(verus_keep_ghost))]
pub use plan::{MergePlan, MergePlanDigest};
