//! The relational MVCC spine of a WORTH home: rows under branches, laws,
//! indexes, persistent naming, schedules, outbound effects, git-like
//! history and disclosed read views, published through one zero-retry
//! writer fence over `worth-store`.
//!
//! ```
//! use worth_authz::FieldPolicy;
//! use worth_id::{SchemaAspectId, TableId};
//! use worth_relational::{AspectDecl, Schema};
//!
//! let item = TableId::new(1);
//! let weight = SchemaAspectId::new(1);
//! let schema = Schema::builder()
//!     .table(item)
//!     .aspect(AspectDecl::fields(weight, item, &[FieldPolicy::Open]))
//!     .build()?;
//! let rules = schema.invariant_digest();
//! # Ok::<(), worth_relational::Error>(())
//! ```

#![forbid(unsafe_code)]

mod approval;
mod authors;
mod commit;
mod components;
mod constraints;
mod derived;
mod effects;
mod error;
mod git;
mod indexes;
#[macro_use]
mod kernel;

#[path = "kernel/job_admission.rs"]
mod job_admission;
pub use job_admission::{
    job_access, job_admission, job_attempt, job_disclosure, job_identity, JobDecision,
};
mod leases;
mod lifecycle;
mod memo;
mod naming;
mod pages;
mod reader;
mod readings;
mod relation_fold;
pub use relation_fold::{FoldEvidence, RelationFold};
mod selection;
pub use selection::FieldSelection;
mod regions;
mod rows;
pub use rows::EffectInput;
mod schedule;
mod schema;
mod tags;
mod view;
mod walks;

pub use approval::{ActionPlan, ApprovalOutcome, ApprovalProgress, CaseReview, GateReadiness};
pub use authors::{authors_of, ReadinessReason};
pub use commit::{
    CommitStage, DelegatedChange, FieldReader, FieldWrites, FreshAuthSpend, ObservationRevision,
    ProtectedBranch, StagedBlobId, Tx, MAIN,
};

pub use constraints::{grant_named, ForkGrantCeiling, InitialOwner};
pub use derived::{CommitWork, DepartingRow, DerivedReport};
pub use effects::record::{decode_effect, encode_effect, EffectRecord, ReplayEffects};
pub use effects::{
    DriverOutcome, EffectIntent, EffectKey, EffectPayload, EffectRetry, EffectStanding,
    EffectState, Inbound, ReconcileOutcome, AUDIT_DESTINATION,
};
pub use error::{
    BrokenReference, ConflictReason, Error, ReferenceBreach, StalePlanReason,
    DEFAULT_RACE_RETRY_LIMIT,
};
pub use git::{
    transition, BranchHead, BranchRef, CommitKind, CommitMeta, ConflictKind, DerivedChoice,
    DurabilityPolicy, HeadWire, MergeConflict, MergeDecision, Movement, Resolutions, Sharing, Side,
    HEAD_WIRE_BYTES, MAX_COMMIT_SUMMARY,
};
pub use indexes::{IndexQuery, KeyProbe};
pub use lifecycle::{
    CommitLifecycle, CommitStageSpec, Fence, HolderCensus, HomeLifecycle, HomeOperation,
    HomeStageSpec, ProtectionCheck, SourceRead,
};
pub use naming::{
    Birth, EntityLineage, EntityName, GroupName, GroupPart, Lineage, LineageOp, MergePosture,
    NameHolder, NameInput, NameKind, NameSelection, NameSpec, NamingBatch, OfEntity, OfGroup,
    OfRelation, PersistentName, RelationEdge, RelationName, ResolutionSelection, ResolvedName,
    SplitPosture,
};
pub use pages::{Incoming, Outgoing, PageCodec, PagedTreeStore};
pub use rows::{class_child_id, cluster_of, LeaseState, LeaseState as LeaseGrant, PRESENCE};
pub use rows::{EffectDisposition, EffectPosture, SchedulePosture};
pub use schedule::{schedule_key, schedules_range, Definition, ScheduleSpec};
pub use schema::{
    decl_numbers, ApprovalDecl, ApprovalTouch, AspectDecl, BranchPolicyDecl, ChangeInputs,
    ChangedRow, CheckReads, ComponentInputs, DependencyStep, DerivedDecl, DerivedOutput,
    DerivedReads, EdgeDirection, EmittedEndpoint, ExtractInput, Extractor, FoldLine, FoldNode,
    FollowHop, GateDecl, GateLanding, GateRefusal, GroupInputs, IndexDecl, InvariantChanges,
    InvariantDecl, InvariantFollow, InvariantRefusal, InvariantScope, InvariantSetDigest,
    LinkInputs, LinkedInput, LinkedTarget, ManualField, ManualSides, MergeLaw, NamingScheme,
    Observed, OrderProblem, OwnerEdge, PairEnd, PairInputs, PathInputs, PolicyGate, ProducerStop,
    Reach, RefMove, Refusal, RelationDecl, RolloutPosture, RowBefore, Schema, SchemaBuilder,
    ScopedRow, SplitLabel, StandingField, TraversalLimit, UniqueDecl, Unproduced, MAX_FOLLOW_NODES,
};
pub use schema::{
    AttemptScope, AttemptStats, Attempts, RelationEnds, SampleOrigin, SettlementCounts,
    SettlementStats,
};
pub use schema::{ProducerDefect, ProducerLabel, RefusedProducer, Stop};
pub use schema::{ReductionPlan, ReductionSource};
pub use tags::{branch_slot, tag_key, tagged, visible_tag};
pub use view::{
    reached, AspectChange, AuthorityPosture, CausalField, ClassOwner, DerivedCauseTree,
    DisclosedCommit, DisclosedFields, EdgeChangeKind, EdgeDiff, ExpectedSharingToken, FieldMerge,
    ImpactReport, LandedRow, MemoDeadline, OrderedRows, OrderedScan, ReadView, RevealAuthorization,
    RevealRequest, RowDiff, Selector, SelectorSource, StepUp, WatchFootprint,
};
pub use walks::{ReachPlan, ReachProbe, WalkLimit, Walked};
pub use worth_ptree::Aabb;
pub use worth_signal::CausalBudget;
pub use worth_value::RankedFootprint;

pub use commit::{
    apply, check_preview_changes, diff_rows, expectation_digest, keep_spills, lanes_of,
    moves_relation, part_row, record_id, record_key, resplice, settle_unsealed, sharing_fields,
    sharing_of, splice, stage, unavailable, with_bypass, Advance, Advancing, DbRoot,
    DeclarationBinding, Destination, EffectFence, EffectQuestion, Expectation, GateFence,
    LogPosition, LoggedDelta, MergeSeal, Move, PendingSpends, Prepared, PreparedLog, RefOp,
    Rehearsal, Remap, ReplayReview, RootDelta, SnapshotPin, SnapshotPins, Staged, Step,
    SupplyRight, TxNonce, Validity,
};
pub use constraints::{
    approval_key, check_shape, class_grant, decode_approval_groups, each_grant, fork_plane,
    gate_scope, gate_verdict, grant_at, grant_cell, nonce_key, preview_sees, principal_key,
    program_nonce_key, protection_key, reconcile_by_law, require_gates, review_by_law, stands,
    AuthorityLanes, Facts, FloorCheck, GateDisclosure, Genesis, GrantReach, Lane,
    MembershipClosure, Moved, Observation, Observes,
};
pub use derived::{put_heads, take_heads, BranchDerived, DerivedHeadWire, DerivedHeads};
pub use effects::{cancel, deadline, effect_key, inherit, ledger_range, reinstate, report};
pub use effects::{reserve_effect, revise_effect, schedule_effect, EffectRevision, EffectSchedule};
pub use git::{
    commit_id, merge_rows, only_holder_scopes, reconcile_holders, restore_name, settle_dead_name,
    CommitGraph, CommitNode, Execution, MergeOutcome, MergeSides, RelationalLimits, SharedCounters,
    Snapshot,
};
pub use indexes::text_policy;
pub use kernel::{stands_with, StandingVerdict};
pub use reader::Reader;
pub use readings::{
    AnswerLine, Candidate, CheckedPrefix, EffectEvidence, FamilyCustody, FamilyOwner, LineKey,
    LineSettled, LineStep, PageRoutes, ReadSession, ReadSource, ReadingId, ReadingKey,
    ReadingLease, Readings, ReadsToCompare, RecipeStamp, RecordedRead, RecordedReads, Standing,
};
pub use regions::RowRegions;
mod keyed;
pub use keyed::{retention_watermark, validate_keyed_row, KeyDecision, NEVER_RETIRED};
pub use lifecycle::{
    admit, ActAsPrincipalOp, ActOp, Admission, AdoptGestureOp, BeginGestureOp, CancelGestureOp,
    CheckpointOp, CherryPickOp, CloseOp, CommitOp, DeleteBranchOp, DriveEffectsOp,
    EnvironmentForkOp, FireScheduleOp, ForkHistoryLineOp, ForkOp, GatePass, GatedOp, HoldSessionOp,
    Holder, KeyedRunOp, MemoPutOp, MergeBranchOp, OpenOp, PinSnapshotOp, PreviewMergeOp,
    ProgramTransitionOp, ReapplyMergeOp, ReconcileBranchOp, RecordApprovalOp, RedoOp,
    ReportEffectOp, ResumeProbeOp, RetireKeyedRunsOp, RetireMemosOp, RevertCommitOp, Role,
    SetEffectPostureOp, SetSharingOp, StageBlobOp, SubscribeOp, TagFrontierOp, Transition, UndoOp,
    WriteRecordsOp,
};
pub use memo::{
    memo_metadata, memo_row, memo_standing, DirectDisclosure, MemoCursor, MemoMetadata,
    MemoRetired, MemoStanding, MemoSweep, MemoSweepLimits, MemoWitness,
};
pub use naming::{held_by, is_lineage_row, lineage_key, validate_name_scope, NameState, Record};
pub use pages::{put_tree, read_body, take_tree, transplant, write_body, Pages, TreeWire};
pub use rows::{
    all_edges, aspect_key, aspect_of, cell, cell_expiry, dead_key, decode_expiry_target,
    directory_key, due_key, expiry_of_key, flight_key, key_entities, keyed_fields,
    keyed_record_key, keyed_record_prefix_range, keyed_row, keyed_row_parts, locate, named,
    ordered_time, policy_key, posture_key, record_expiry_range, source_record, turn_key,
    validate_emission, validate_witness, wait_key, ApprovalRow, BranchSharingRow, ClusterSpec,
    CommitWrite, CustodyRow, DerivedDispute, DirectoryRow, DisclosureInput, Draft, Edge, EffectRow,
    EmissionSource, GrantRow, GrantWire, HomePosture, LoggedWrite, MemoInput, MemoQuery,
    MergeReviewRow, NameHolderRow, PrincipalRow, ReferenceMarkerRow, RowChange, RowKey,
    RowMergeMode, RowRead, RowSpace, RowVersion, Scope, SpillKind, SpillRef, StoredCell,
    StoredValue, SystemCluster, TagRow, UniqueClaimRow, WorkInput, ALL_DESTINATIONS, AUTHORED,
    KEYED_RECORD_TABLE, MAX_DESTINATIONS, MAX_READING_UNITS, NO_ITEM, RESERVED_CLUSTERS,
    SPILL_THRESHOLD_BYTES,
};
pub use schema::Order;
pub use view::{
    disclosable, next_boundary, posture_lanes, posture_of, relation_bound, require_branch_right,
    require_branch_unmoved, upcoming, AccessCache, Landing,
};
