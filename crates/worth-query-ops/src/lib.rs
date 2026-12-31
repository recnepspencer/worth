//! Operator facade for an open [`Home`](worth_query_host::Home): backups,
//! archives, storage maintenance, effect dispatch, schedule ticking, home
//! workers, branch reconciliation, diagnostics, break-glass governance,
//! standing bindings and read-replica wire handles.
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

mod diagnostics;
mod ext;
mod governance;
mod ops_home;
mod routes;
mod work;
mod worker;

pub use diagnostics::{Diagnostics, TransactionFeed};
pub use ext::{
    detached_compute, OpsDraftExt, OpsErrorExt, OpsGovernanceTxExt, OpsRefTransactionExt,
    OpsSessionExt, PinnedSnapshotOpsExt,
};
pub use governance::Governance;
pub use ops_home::{ExpiredRecordRetirement, MemoRetirement, OpsHome, RecordWatch, Transition};
pub use routes::HomeWorkerBuilder;
pub use work::{HomeTask, HomeTurn, HomeWork, IssuedWork};
pub use worker::{HomeWorker, RunningHomeWorker};
pub use worth_authz::{
    plugin_forbidden_rights, AuthenticatedEvent, BranchOperation, FreshAuthRequest,
    FreshAuthenticator, PrincipalStatus, ProtectionRule, MAX_DELEGATION_DEPTH,
};
pub use worth_home::{
    tick_of, timestamp_of, try_tick_of, AuditEffect, AuditEvent, AuditPublication, AuditWrite,
    BreakGlassAudit, BreakGlassReason, BreakGlassRequest, Dispatch, DriveReport, EffectDriver,
    EffectPin, Elevation, Fired, LiveDispatch, Occurrence, PostureChange, PrefixReport, Probe,
    ProbeResumption, ProviderAttempt, ProviderFence, Reconciled, ReconciliationStatus,
    RecordedAccount, ReplicaStatus, ScheduleTick, TransactionEvent, TransactionKind, WorkDue,
    WorkLaneMask, MAX_BREAK_GLASS_REASON, MAX_BREAK_GLASS_TTL,
};
pub use worth_id::RecoveryEpoch;
pub use worth_query_host::{Error, RelayedPage};
pub use worth_query_runtime::{
    audit_publications, inspect_audit, BackupArchive, Coverage, EffectField, FieldRevision,
    HomeConfig, InspectionRevision, InstalledRelease, MemoStats, PlatformRecordGrant,
    ProducerStats, ReadReplica, ReadingStats, ReplicaConnection, ReplicaSite, ReplicaSource,
    ReportConnection, ReportStatus, SampleOrigin, ScheduleRegistration, StandingBinding,
    StandingBindings, Supplying, TimeSelection, VerifiedBase, VerifiedPrefix,
};
pub use worth_query_settle::SettledWork;
pub use worth_relational::{
    job_access, job_admission, job_disclosure, job_identity, AttemptStats, Attempts, CausalBudget,
    CommitMeta, DerivedCauseTree, DriverOutcome, EffectDisposition, EffectInput, EffectIntent,
    EffectPayload, EffectPosture, EffectQuestion, EffectRecord, EffectStanding, EffectState, Fence,
    FieldMerge, HeadWire, HolderCensus, IdempotencyKey, ImpactReport, Inbound, InvariantSetDigest,
    JobDecision, LeaseState, MemoSweepLimits, MergeDecision, MergePosture, NameInput, NameKind,
    NameSpec, NamingBatch, OfEntity, ReconcileOutcome, ReferenceBreach, SchedulePosture,
    SettlementCounts, SplitPosture, StandingVerdict, TraversalLimit, DEFAULT_RACE_RETRY_LIMIT,
};
pub use worth_signal::{MissedTicks, Temporal};
pub use worth_store::{
    AnchorRequest, ArchiveEnd, ArchiveId, ArchivePlan, ArchiveState, ArchiveStatus, AuditInterval,
    AuditSigner, BackupCut, BackupId, BackupReceipt, BackupRequest, CacheStats, Media,
    MediaCounterSnapshot, RangeReceipt, ReclaimLimits, ReclaimReport, RecoveryLimits,
    RecoveryPoint, ReplicaPoint, ReseedReason, ScrubReport, SignedAnchor, StorageBudgetEnvelope,
    VerifiedChain,
};
