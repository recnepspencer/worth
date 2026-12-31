//! The consumer front door of WORTH: one [`Home`] per program, opened on
//! any [`Media`] (a directory or RAM) under one [`HomeConfig`]; one
//! [`Session`] per principal with explicit read authority; immutable,
//! shareable [`PinnedSnapshot`]s; one write door, [`Session::act`],
//! running declared actions the spine checks against the program's
//! invariants; branches, merges, a history tree, gestures, keyset-paged
//! queries, live queries and change streams, managed compute and the fleet's rollout of
//! the program's row rules. Every read is
//! disclosed to its principal, and a hidden row answers exactly as an
//! absent one. Consumers depend on this crate and `worth-query-decl` only.
//! Every declared field is its own aspect: written, read, projected,
//! indexed and merged (by its declared law) on its own.
//!
//! ```
//! use std::sync::Arc;
//! use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthAction, WorthEntity};
//! use worth_query_decl::Ability;
//! use worth_query_host::{Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock};
//! use worth_query_decl::{Rights, ScopeKey, Timestamp};
//! use worth_query_host::{RamDisk, RamMedia, Run, SnapshotRead, MAIN};
//! #[derive(WorthEntity)]
//! #[worth(name = "notes.note")]
//! pub struct Note { pub title: BoundedString<64> }
//! #[derive(WorthAction)]
//! #[worth(name = "notes.write", writes(Note))]
//! pub struct WriteNote;
//! worth_program! { pub struct Notes; name: "notes", declare: [Note, WriteNote], authorization: BranchAuthorization::all_from(RebacPolicy::new()) }
//! let config = HomeConfig::new(HomeId::from_bytes([7; 16]), Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))), worth_query_host::CursorKey::new([7; 32]));
//! let (home, _) = Home::<Notes>::open(RamMedia::new(&RamDisk::new()), config)?;
//! let ada = home.govern(|tx| tx.set_principal(b"ada", true))?.0;
//! let rights = Rights::of(&[Ability::Read, Ability::Write]);
//! home.govern(|tx| tx.grant(&Grant::allow(worth_query_host::grant_named(b"ada"), ada, rights, GrantTarget::Scope(ScopeKey::DEFAULT))))?;
//! home.govern(|tx| tx.grant(&Grant::allow(worth_query_host::grant_named(b"ada@main"), ada, Rights::of(&[Ability::Enter, Ability::Commit]), GrantTarget::Branch(MAIN))))?;
//! let session = home.session(ada)?;
//! let (note, _) = session.act(Run::fresh(ada, WriteNote), |d, _| d.insert(Note { title: BoundedString::new("hello")? }))?.executed()?;
//! assert_eq!(session.pin()?.row(note)?.title.as_str(), "hello");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A pending row may point forward to another row in the same callback.
//!
//! ```
//! use worth_query_decl::{EntityRef, WorthKey, WorthProducer, WorthEntity};
//! use worth_query_host::{ProducerStop, RowSet};
//! #[derive(WorthEntity)]
//! #[worth(name = "ledger.loan")]
//! pub struct Loan { pub months: u64 }
//! #[derive(Clone, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
//! #[worth(name = "ledger.month", version = 1)]
//! pub struct Month(EntityRef<Loan>, u64);
//! #[derive(WorthEntity)]
//! #[worth(name = "ledger.payment", disclosed_with = Loan, via = loan, emitted_key = Month)]
//! pub struct Payment {
//!     pub loan: EntityRef<Loan>,
//!     #[worth(link = Next)]
//!     pub next: Option<EntityRef<Payment>>,
//! }
//! #[derive(worth_query_decl::WorthRelation)]
//! #[worth(name = "ledger.next", from = Payment, to = Payment, max_out = 1, on_delete = block)]
//! pub struct Next;
//! #[derive(WorthProducer)]
//! #[worth(name = "ledger.schedule", subject = Loan, output = u64, emits(Payment))]
//! pub struct Schedule;
//! fn schedule(rows: &mut RowSet<Schedule>, loan: EntityRef<Loan>) -> Result<(), ProducerStop> {
//!     let last = rows.target::<Payment>(Month(loan, 2))?;
//!     rows.put(Month(loan, 1), NewPayment { next: Some(last.into()) })?;
//!     rows.put(Month(loan, 2), NewPayment { next: None })?;
//!     Ok(())
//! }
//! ```
#![forbid(unsafe_code)]

mod builder;
mod compute;
mod config;
mod diagnostics;
mod disclose;
mod effects;
mod error;
mod gesture;
mod history;
mod home;
mod kernel;

mod live;
mod memo;
mod query;
mod read;
mod reconcile;
mod schedule;
mod session;
mod write;

pub use builder::{AutoInstall, HomeBuilder, InstallEntries, InstallParts, PartBuilder};
pub use compute::{detached_compute, ManagedComputeJob};
pub use config::{CursorKey, ExecutionProfile, HomeConfig, QueryPolicy, ReplicaRoutingPolicy};
pub use diagnostics::{
    Diagnostics, LiveDispatch, TransactionEvent, TransactionFeed, TransactionKind,
};
pub use disclose::{DisclosedEntity, FieldRevision};
pub use effects::HomeWorkerBuilder;
pub(crate) use error::Unknown;
pub use error::{
    CursorRefusal, Demanded, EmissionOwner, Error, IdempotencyUnknownReason, RefusalKind,
    RefusedProducer,
};
pub use gesture::WorkspaceGesture;
pub use history::{Bookmark, HistoryLine, HistoryStep, RedoKind, RedoOffer, RedoWire};
pub use home::{
    audit_publications, inspect_audit, BackupArchive, Coverage, DisclosureFingerprint,
    ExpiredRecordRetirement, Governance, GovernanceTx, Home, HomeTask, HomeTurn, HomeWork,
    HomeWorker, InspectionRevision, InstalledRelease, IsolatedHome, IssuedWork, MemoRetirement,
    ObservedValue, ProtectedBranch, ReadReplica, ReplicaConnection, ReplicaSite, ReplicaSource,
    ReportConnection, ReportStatus, RestoreReport, RunningHomeWorker, StandingBinding,
    StandingBindings, TimeSelection, VerifiedBase, VerifiedPrefix,
};
pub use worth_home::{DeliveryPolicy, MaintenancePolicy, RecordKey, RecordPage, SchedulePolicy};
pub use worth_query_decl::__macro::{
    host_admit as admit, host_approval_case as approval_case, host_producer as producer,
    host_recipe as recipe,
};
pub use worth_query_decl::lowering::{
    decode_admitted, encode_column, AnswerRef, BlobRef, ChangedKey, CheckVerdict, ComponentRef,
    DecodeBudget, Delta, Derivation, Direction, Disclosed, EdgeDirection, FoldLaw, Follow,
    Footprint, GroupRef, LinkChange, LinkDelta, NoRefusal, OrderedProbe, Reduced, RefOrigin,
    RelationId, Row, RuleChanges, Sealed, SetProbe, SettledRef, Value, ValueError, Watch,
};
pub use worth_query_decl::{AuthChallengePolicy, FollowPath};
pub use worth_relational::{
    job_access, job_admission, job_disclosure, job_identity, JobDecision, DEFAULT_RACE_RETRY_LIMIT,
};
pub use worth_relational::{
    AttemptStats, Attempts, BrokenReference, DependencyStep, OrderProblem, ProducerDefect,
    ReferenceBreach, RelationalLimits, Stop,
};

pub use error::AnswerRefusal;
pub use home::{AnswerRejection, UploadedParts};
pub use live::{
    Accepted, Aggregate, Changes, CommitWatch, DisplayChange, DisplayFrame, DisplayStep,
    FieldPatch, Foldable, Folded, Frame, GroupBy, GroupDelta, GroupFrame, Grouped, Live,
    LiveDelivery, LiveDisplay, LiveFold, LiveSettled, LiveStats, LiveStreamController, Offer, Pace,
    PageFrame, Paged, RecordWatch, RelayedPage, RowDelta, SettledDelta, Unfolded,
};
pub use memo::{MemoBudget, MemoStats, ProducerStats, ReadingStats, SampleOrigin};
pub use query::{Cursor, QueryPage, QueryPlan, Ranked};
pub use read::{
    BrokenPick, CaseOutput, ChangeKind, Confined, CurrentAnswer, DisplayQuestion, EdgeChange, Gap,
    Incomplete, JobContext, JobEnd, JobStanding, JobTicket, MemoWriter, NeighborBatch, Picked,
    PinnedSnapshot, PreviewSnapshot, RetiredAnswer, ReviewedHead, RowChange, SettledPage,
    SettledView, Shown, SnapshotRead, Standing, Walk, WalkRelation,
};
pub use session::{
    reveal_intent, Approval, CherryPickReview, CommitLogPage, CommitRecord, DerivedConflict,
    FieldConflict, InspectedCherryPick, InspectedRevert, LandedEdge, LandedRow, LandingOutcome,
    LifecycleConflict, LiveId, MergeConflict, MergeReview, RefTransaction, Reopened, RevertReview,
    RevertSide, Session, SessionBranches, SignedMergePlan, SignedMergePreparation,
    SignedMergeReceipt, SignedMergeStatus, StagedSignedMerge, TagChange,
};
pub use worth_query_settle::{
    Below, Departing, EarlierReads, NamePlan, PathStep, ProducerReads, ProducerStop, Reached,
    RowSet, Unproduced,
};
pub use worth_query_settle::{SettledWork, UndecidedReason};

pub use write::{
    action_intent, Acted, ActionPlan, Asked, Committed, Draft, EditStage, EditView, EffectField,
    PlatformRecordGrant, PreparedPreview, Run, RunKey, SignedTotal, StagedPreview, Supplying,
    Transition,
};

pub use worth_authz::{
    plugin_forbidden_rights, ApprovalDiscard, ApprovalFreshness, ApprovalSubject,
    AuthenticatedEvent, BranchOperation, DisclosedRow, FieldAccess, FreshAuthIssuer,
    FreshAuthProof, FreshAuthRequest, FreshAuthenticator, Grant, GrantTarget, IntentDigest,
    PrincipalStatus, ProtectionRule, MAX_DELEGATION_DEPTH,
};
pub use worth_exec::{
    CancellationSource, CancellationToken, ChargedBytes, Error as ExecError, ExecutionBudget,
    ExecutionRequestPolicy, ExecutionStop, Loan, Reading as MeterReading, Usage, Work, WorkLedger,
};
pub use worth_home::EffectPin;
pub use worth_home::{
    timestamp_of, try_tick_of, Dispatch, DriveReport, EffectDriver, Fired, Occurrence, Probe,
    ProviderAttempt, ProviderFence, ScheduleTick,
};
pub use worth_home::{
    ApprovalProposal, ApprovalReadiness, AuditEffect, AuditEvent, AuditPublication, AuditWrite,
    BlobUpload, BranchIntent, CheckpointReport, ExtraClauses, LaterAuthority, LaterRevocations,
    PrefixReport, ProbeResumption, RecordedAccount, ReplicaStatus, RetainedEffects,
};
pub use worth_home::{
    BreakGlassAudit, BreakGlassReason, BreakGlassRequest, Divergence, Elevation, OpenReport,
    Receipt, MAX_BREAK_GLASS_REASON, MAX_BREAK_GLASS_TTL,
};
pub use worth_home::{CommitNotice, PostureChange, Reconciled, ReconciliationStatus};
pub use worth_id::{encode_hex, BranchId, CommitId, Domain, HomeId, RecoveryEpoch, Stamp};
pub use worth_merge::ApprovalDigest;

/// The most rows an invariant's followed path may enter before a commit
/// is refused with `FollowBudget`.
pub use worth_relational::MAX_FOLLOW_NODES;
pub use worth_relational::{grant_named, SettlementCounts};
pub use worth_relational::{
    ApprovalOutcome, ApprovalProgress, CausalBudget, ClassOwner, CommitMeta, DerivedCauseTree,
    DerivedReport, EdgeChangeKind, EntityLineage, GateReadiness, ImpactReport, LeaseGrant,
    LeaseState, ReadinessReason, StagedBlobId, StandingVerdict,
};
pub use worth_relational::{
    Birth, BranchHead, ConflictKind, DerivedChoice, DurabilityPolicy, EntityName,
    ExpectedSharingToken, Fence, FieldMerge, ForkGrantCeiling, HeadWire, HolderCensus,
    MergeDecision, MergePosture, NameInput, NameSelection, NamingBatch, OfEntity, ResolvedName,
    Sharing, Side, SplitPosture, TraversalLimit, WalkLimit, AUDIT_DESTINATION, HEAD_WIRE_BYTES,
    MAIN,
};
pub use worth_relational::{
    DriverOutcome, EffectDisposition, EffectInput, EffectIntent, EffectPayload, EffectPosture,
    EffectQuestion, EffectRecord, EffectRetry, EffectStanding, EffectState, IdempotencyKey,
    Inbound, ReconcileOutcome, SchedulePosture,
};
pub use worth_relational::{InvariantSetDigest, MemoSweepLimits, RolloutPosture};
pub use worth_signal::{
    AsyncPolicy, Backoff, Batch, Command, Completion, CompletionToken, DeliveryCursor, EdgeGraph,
    Error as SignalError, FlightLook, FlightPolicy, FlightTable, FlightTicket, MissedTicks, NodeId,
    Obligation, ObligationPool, ObligationTicket, RetryLimit, RetryPolicy, Serving, SharedWindow,
    Signal, Temporal, Tick, TickSpan, Wakes,
};
pub use worth_store::{
    AnchorRequest, ArchiveEnd, ArchiveId, ArchivePlan, ArchiveState, ArchiveStatus, AuditInterval,
    AuditSigner, BackupCut, BackupId, BackupReceipt, BackupRequest, BatchingPolicy, BirthKey,
    BlobReader, CacheStats, DirectoryMode, Error as StoreError, FsMedia, Media,
    MediaCounterSnapshot, RamDisk, RamMedia, RangeReceipt, ReclaimLimits, ReclaimReport,
    RecoveryLimits, RecoveryPoint, ReplicaConfig, ReplicaPoint, ReseedReason, ScrubReport,
    SharedCachePool, SignedAnchor, StorageBudgetEnvelope, StorageCache, StoragePolicy, TailFence,
};
pub use worth_value::{
    Clock, KeyProvider, KeyVersion, KmsScope, LocalKmsProvider, ManualClock, RawBytes,
    RevealedSecret, SystemClock,
};
