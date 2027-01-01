//! The verified decisions of the relational spine: whether a deletion set is
//! closed under the owned-cascade and delete rules, whether a prepared delta
//! is admitted under the writer fence, whether two deltas are disjoint, the
//! O(V + E) mint order of a naming batch, the idempotency of keyed runs
//! and effect reconciliation, the grant windows and reach an authority
//! posture rests on, where a field's bytes are stored and which split
//! history may return.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-relational/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proof erased. The callers are checked by the crate's suite.

#![allow(unexpected_cfgs)]
#![allow(clippy::ptr_arg, reason = "the verifier reasons about `Vec` views")]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod admission;
mod answer_line;
mod approved_case;
mod birth;
pub(crate) use birth::{advance_birth, birth_partition, birth_run, birth_seed, TransactionStamp};
mod cascade;
mod cohort_close;
mod components;
mod deadline;
mod deleted_restore;
mod reduction_view;
pub(crate) use reduction_view::reduction_source;
mod group_occupancy;
mod idempotency;
mod index_source;
mod mint_order;
mod name_batch;
mod posture;
mod reference;
pub(crate) use reference::{admit_references, ReferenceAdmission};
mod refusal_verdict;
mod relation_fold;
mod settlement;
mod spill;
mod split_lineage;
mod withdrawal;
pub(crate) use withdrawal::{
    accepted_correspondence, affected_holder, carry_reference, classify_import,
    correspondence_step, fresh_correspondence, import_source, merge_changed, opening_match,
    ranked_loan, ranked_lookup, renews_holder, request_survives, role_admitted, same_life,
    sweep_permits_unlink, transfer_step, transport, Affected, Bridge, Correspondence, HolderChange,
    ImportLife, Life, TransferStep, Transport, TransportDecision,
};
// Prove the public check methods in the same suite without a Cargo edge.
#[cfg(verus_keep_ghost)]
#[path = "../../../worth-query-decl/src/verdict.rs"]
mod verdict;

pub(crate) use admission::{admit_commit, disjoint_deltas, Dependency, Verdict};
pub use answer_line::StandingVerdict;
pub(crate) use answer_line::{
    admit_witnessed, checked_prefix, citable, current_answer_unique_and_disclosed, line_crossings,
    line_epoch, line_origin, line_owes, line_seals, line_step, line_verdict, line_write,
    release_family, same_subject, AnswerChoice, LineEpoch, LineOrigin,
};
pub(crate) use approved_case::{admit_case, case_frames, case_principal, case_step, CaseStep};
pub(crate) use cascade::{admit_cascade, CascadeEdge, EdgeRule};
pub(crate) use cohort_close::{
    after_close, consumes_input, contested_claim, first_pending, handoff_waits, pending_plans,
    pool_waits, prior_source, sibling_handoff, CloseStep, PlanInput, PriorSource,
};
pub(crate) use components::{
    conducts, edge_phases, link_endpoint, partition_change, prefer_member, write_label, EdgePhase,
    PartitionChange,
};
pub(crate) use deadline::{deadline_meet, earliest, first_deadline, follow_output, DeadlineSource};
pub use deleted_restore::stands_with;
pub(crate) use deleted_restore::{restore_deleted_name, Restoration};
pub(crate) use group_occupancy::{admit_group_birth, group_move, group_ready, group_step};
pub use idempotency::ReconcileOutcome;
pub(crate) use idempotency::{
    admit_key, decide_write, raised, reconcile, retires, retry_delay, KeyAdmission, Reconciled,
    Standing, WriteDecision, UNBOUNDED,
};
pub(crate) use index_source::{index_source, IndexSource};
pub(crate) use mint_order::{check_order, kahn, MAX_BATCH};
pub(crate) use name_batch::{admit_entity_batch, admit_entity_rebirth};
pub(crate) use posture::{reach_step, window, Window};
pub use refusal_verdict::{report_refusal, RefusalReport};
pub(crate) use relation_fold::{
    admit_fold, fold_apply, fold_binding, fold_field, fold_payload, fold_present,
    fold_public_error, fold_target,
};
pub(crate) use settlement::{
    outside_class, population_ready, record_departure, shared_eval_charge, strict_input,
};
pub(crate) use spill::{
    admit_stored_slot, classify_spill, SpillDisposition, MAX_STORED_BYTES, SPILL_THRESHOLD_BYTES,
};
pub(crate) use split_lineage::{
    exact_origin, missing_side, resolve_split, split_handoff, split_revival, SplitAction,
    SplitCandidate, SplitResolution, SplitSide,
};

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;
}
