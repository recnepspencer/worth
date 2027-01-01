//! Internal shared runtime core underneath `worth-query-host`,
//! `worth-query-open`, and `worth-query-ops`.
//!
//! ```
//! use worth_query_runtime::{Error, ErrorKind};
//! let err = Error::live_closed();
//! assert_eq!(std::mem::size_of::<Error>(), std::mem::size_of::<usize>());
//! assert_eq!(err.category(), ErrorKind::Unavailable);
//! ```
#![forbid(unsafe_code)]

mod config;
mod core;
mod error;
mod kernel;
mod memo;

pub use config::{
    config_engine, CursorKey, ExecutionProfile, HomeConfig, QueryPolicy, ReplicaRoutingPolicy,
};
pub use core::observed::{ReportConnection, ReportStatus};
pub use core::{
    action_id, again, asking_basis, asking_branch, asking_evidence, asking_family,
    asking_into_family, asking_new, asking_question, asking_set_family, asking_set_value,
    asking_until, asking_value, audit_publications, backup_archive_mut, backup_release,
    case_output_from_confined, case_output_into_row, commit_log_page, corrupt, discloses_alike,
    durable_layout, ends_request, governance_record_write, head_decides, history_page,
    inspect_audit, passing, program_space, read_keyed, read_part, record_of, run_schedules,
    scan_keyed, scan_keyed_filtered, schedulable, schedule_id, schedule_result,
    session_history_page, supplying_into_parts, supplying_new, supplying_push_part,
    verified_prefix_parts, write_expiring_keyed, write_keyed, AnswerChecks, AnswerRejection,
    Asking, Asks, BackupArchive, Bindings, BoundPart, BrokenPick, Call, CaseCallback, CaseOutput,
    CaseProducer, Cases, ChangesDriver, CommitLogPage, CommitRecord, Core, Coverage,
    DisclosureFingerprint, EffectField, Evidence, FamilyInspector, Fenced, FieldRevision, Gap,
    Handler, InspectionRevision, Installed, InstalledRelease, KeyedScan, LiveFoldDriver, LiveId,
    LiveSettledDriver, LiveStats, Mark, NeighborBatch, ObservedValue, Occupancy, PairQuery, Picked,
    Pinned, PlatformRecordGrant, ProtectedBranch, QueryPlan, Question, RawSettledDelta,
    RawSettledFrame, RawSettledPage, ReadReplica, Recipe, RecipeRun, Recipes, RecordWatchPoller,
    ReplicaConnection, ReplicaRow, ReplicaSite, ReplicaSource, Retiring, Route, RuntimeBranchesOps,
    RuntimeCaseBuilder, RuntimeCommitted, RuntimeComputeOps, RuntimeConflictReviewOps,
    RuntimeDraft, RuntimeDraftOps, RuntimeGovernanceTx, RuntimeHome, RuntimeHomeReview,
    RuntimeLive, RuntimeLiveGroup, RuntimeQueryPage, RuntimeReadOps, RuntimeReadiness,
    RuntimeRecipeBuilder, RuntimeRefTransaction, RuntimeRefTxOps, RuntimeScheduleWrite,
    RuntimeSession, RuntimeSessionOps, RuntimeSessionSupply, RuntimeSnapshot, ScheduleRegistration,
    ScheduleRegistry, SignedMergeReceipt, SignedMergeStatus, SignedTotal, Standing,
    StandingBinding, StandingBindings, Supplying, TagChange, TimeSelection, UploadedParts,
    VerifiedBase, VerifiedPrefix, WalkRelation,
};
pub use error::{
    error_backup_indeterminate, error_closed_effect, error_from_answer_refusal, error_from_inner,
    error_inner, error_into_inner, error_is_store_outside_coverage, error_schedule_failures,
    fatal_schedule_cause, AnswerRefusal, CursorRefusal, Demanded, EmissionOwner, Error, ErrorInner,
    ErrorKind, FormulaFault, GateRefusal, IdempotencyUnknownReason, Interruption, OpenErrorExt,
    RefusalSpec, RefusedProducer, Unknown, Violation,
};
pub use kernel::{
    accept_flight, admit_page, admit_platform_record_write, admit_record_writer, admit_review,
    admit_schedule_claim, admit_slot_write, admit_subaction, batch_basis_join, binds_actor,
    can_carry, can_serve, child_cutoff, covers_answer, covers_attempt, covers_edit, fold_notify,
    fold_save, plan_poll, refusal_does_not_wedge, release_schedule_claim, replayable_leaf,
    retain_answer, same_question, stack_room, watch_retry, Cut, OfferDisposition, PageAdmission, PollPlan,
    Retention,
};
pub use memo::{
    stored_decode, stored_encode, stored_generation, stored_metadata, stored_producer,
    stored_stamp, stored_standing_under, Answer, Answers, Cached, Completion, FlightKey, Landed,
    Leader, Lookup, MemoBudget, MemoStats, MemoStore, ProducerStats, ReadingStats, Recording,
    Reservation, SampleOrigin, Samples, Selection, StoredDemand, StoredGestureOffer,
    StoredGestureSlots, StoredInput, StoredMemoBinding, Witness,
};
