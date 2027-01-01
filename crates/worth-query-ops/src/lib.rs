//! Operator facade for an open [`Home`](worth_query_host::Home): backups,
//! archives, storage maintenance, effect dispatch, schedule ticking, home
//! workers, branch reconciliation, diagnostics, break-glass governance,
//! standing bindings, signed merges, live feeds, compute jobs, and read-replica
//! wire handles.
//!
//! ```
//! use worth_query_ops::{HomeWorkerBuilder, OpsHome};
//! fn drive<P: worth_query_decl::WorthProgram>(
//!     home: &worth_query_host::Home<P>,
//! ) -> Result<(), worth_query_host::Error> {
//!     let _ops = OpsHome::new(home);
//!     HomeWorkerBuilder::new(home).build()?.step()?;
//!     Ok(())
//! }
//! ```
#![forbid(unsafe_code)]

mod compute;
mod diagnostics;
mod ext;
mod governance;
mod live;
mod ops_home;
mod routes;
mod signed;
mod work;
mod worker;

pub use compute::{JobContext, ManagedComputeJob, MemoWriter, OpsPreviewExt};
pub use diagnostics::{Diagnostics, TransactionFeed};
pub use ext::{
    detached_compute, OpsCommittedExt, OpsConflictReviewExt, OpsDraftAdvancedExt, OpsDraftExt,
    OpsErrorExt, OpsGovernanceTxExt, OpsGovernanceWriteExt, OpsQueryPageExt, OpsReadExt,
    OpsReadinessExt, OpsRefTransactionExt, OpsSessionBranchesExt, OpsSessionExt,
    PinnedSnapshotOpsExt, PlatformSupply,
};
pub use governance::Governance;
pub use live::{
    Changes, LiveFold, LiveSettled, OpsLiveExt, OpsLiveGroupExt, SettledDelta, SettledPage,
};
pub use ops_home::{ExpiredRecordRetirement, MemoRetirement, OpsHome, RecordWatch, Transition};
pub use routes::HomeWorkerBuilder;
pub use signed::{SignedMergePlan, SignedMergePreparation, StagedSignedMerge};
pub use work::{HomeTask, HomeTurn, HomeWork, IssuedWork};
pub use worker::{HomeWorker, RunningHomeWorker};
pub use worth_authz::{
    plugin_forbidden_rights, AuthenticatedEvent, BranchOperation, FreshAuthRequest,
    FreshAuthenticator, PrincipalStatus, ProtectionRule, MAX_DELEGATION_DEPTH,
};
pub use worth_exec::BackgroundWorker;
pub use worth_exec::{CancellationSource, Loan, Reading as MeterReading, Usage};
pub use worth_home::{
    tick_of, timestamp_of, try_tick_of, AuditEffect, AuditEvent, AuditPublication, AuditWrite,
    BreakGlassAudit, BreakGlassReason, BreakGlassRequest, Dispatch, DriveReport, EffectDriver,
    EffectPin, Elevation, Fired, LiveDispatch, Occurrence, PostureChange, PrefixReport, Probe,
    ProbeResumption, ProviderAttempt, ProviderFence, Reconciled, ReconciliationStatus, RecordKey,
    RecordPage, RecordedAccount, ReplicaStatus, ScheduleTick, TransactionEvent, TransactionKind,
    WorkDue, WorkLaneMask, MAX_BREAK_GLASS_REASON, MAX_BREAK_GLASS_TTL,
};
pub use worth_id::RecoveryEpoch;
pub use worth_query_decl::lowering::{
    decode_admitted, encode_column, AnswerRef, CheckVerdict, DecodeBudget, Derivation, Direction,
    EdgeDirection, FoldLaw, GroupRef, NoRefusal, Reduced, RefOrigin, RelationId, Sealed,
    SettledRef, ValueError, Watch,
};
pub use worth_query_host::Error;
pub use worth_query_runtime::{
    audit_publications, inspect_audit, BackupArchive, BrokenPick, CommitLogPage, CommitRecord,
    Coverage, DisclosureFingerprint, EffectField, FieldRevision, Gap, HomeConfig,
    InspectionRevision, InstalledRelease, LiveId, LiveStats, MemoStats, NeighborBatch,
    ObservedValue, OpenErrorExt, PairQuery, Picked, PlatformRecordGrant, ProducerStats,
    ProtectedBranch, QueryPlan, ReadReplica, ReadingStats, ReplicaConnection, ReplicaSite,
    ReplicaSource, ReportConnection, ReportStatus, SampleOrigin, ScheduleRegistration,
    SignedMergeReceipt, SignedMergeStatus, SignedTotal, StandingBinding, StandingBindings,
    Supplying, TagChange, TimeSelection, VerifiedBase, VerifiedPrefix, WalkRelation,
};
pub use worth_query_settle::{SettledWork, UndecidedReason};
pub use worth_relational::{
    job_access, job_admission, job_attempt, job_disclosure, job_identity, ApprovalProgress,
    AttemptStats, Attempts, Birth, CausalBudget, ClassOwner, CommitMeta, DerivedCauseTree,
    DriverOutcome, EffectDisposition, EffectInput, EffectIntent, EffectPayload, EffectPosture,
    EffectQuestion, EffectRecord, EffectStanding, EffectState, EntityLineage, ExpectedSharingToken,
    Fence, FieldMerge, GateReadiness, HeadWire, HolderCensus, IdempotencyKey, ImpactReport,
    Inbound, InvariantSetDigest, JobDecision, LeaseState, MemoSweepLimits, MergeDecision,
    MergePosture, NameInput, NameKind, NameSpec, NamingBatch, OfEntity, ReadinessReason,
    ReconcileOutcome, ReferenceBreach, SchedulePosture, SettlementCounts, Sharing, SplitPosture,
    StandingVerdict, TraversalLimit, WalkLimit, DEFAULT_RACE_RETRY_LIMIT,
};
pub use worth_signal::{MissedTicks, Temporal};
pub use worth_store::{
    AnchorRequest, ArchiveEnd, ArchiveId, ArchivePlan, ArchiveState, ArchiveStatus, AuditInterval,
    AuditSigner, BackupCut, BackupId, BackupReceipt, BackupRequest, CacheStats, Media,
    MediaCounterSnapshot, RangeReceipt, ReclaimLimits, ReclaimReport, RecoveryLimits,
    RecoveryPoint, ReplicaPoint, ReseedReason, ScrubReport, SignedAnchor, StorageBudgetEnvelope,
    VerifiedChain,
};
