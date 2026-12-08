#![allow(
    clippy::manual_map,
    clippy::needless_bool,
    clippy::match_like_matches_macro,
    clippy::ptr_arg,
    clippy::question_mark,
    reason = "the verifier specifies these bodies over Vec and explicit matches"
)]

//! What a three-way merge decides, as pure functions over canonical bytes and
//! event ranks.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them. Callers hand in values they
//! read from retained history; nothing here reads, stores or publishes.

mod canonical_bytes;
mod causal_recompute;
mod conditional_node_merge;
mod custody_gate;
mod disclosure;
mod lifecycle_resolution;
mod naming;
mod naming_replay;
mod rebac_merge_gate;
mod reconciler;
mod signed_delta;
mod structural_merge;

#[cfg(not(verus_keep_ghost))]
pub use causal_recompute::selected_in_order;
pub use causal_recompute::{select_affected_outputs, verify_causal_read_set_currency};
pub use conditional_node_merge::{reconcile_active_arm, retire_inactive_arm_projection};
pub use custody_gate::{
    check_aftermath_rewind, check_aftermath_settled, check_effect_rewind,
    check_obligation_participant, check_outbound_dispatch_settled, check_program_epoch,
    CustodyVerdict, ProgramEpoch,
};
pub use disclosure::{check_predeclared, classify_visible, discloses, Disclosure, VisibleAnswer};
pub use lifecycle_resolution::{resolve_modify_delete, validate_restorations, LifecycleEdit};
pub use naming::{decide_naming, NamingVerdict};
pub use naming_replay::{decide_binding, decide_transition, shared_birth};
pub use rebac_merge_gate::{
    carries_emergency_elevation, check_subject_reach, detect_grant_mutation,
    reject_emergency_elevation, unreached_subjects, GrantStanding, SubjectReach,
};
pub use reconciler::{
    admit_union_only, apply_directed_patch, check_all_bases_agree, compensate_patch,
    compensating_events, corresponding_key, counter_delta, history_accounts_for, patched_presence,
    reconcile_counter, reconcile_field, reconcile_member, ComparatorVerdict, Compensation,
    ConcurrentRule, CounterEvent, CustomPolicyLaws, FieldOutcome, FieldSides, KeyedCandidate,
    MemberOutcome, MergePolicy, PatchedCount, PatchedTag, TagPresence,
};
pub use signed_delta::{Sign, SignedDelta};
pub use structural_merge::{
    compute_merge_footprint_delta, preserve_parent_child_ownership, FootprintDelta,
};
