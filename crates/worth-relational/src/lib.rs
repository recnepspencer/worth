//! The relational MVCC spine of a WORTH home: rows under branches, laws,
//! indexes, persistent naming, schedules, outbound effects, git-like
//! history and disclosed read views, published through one zero-retry
//! writer fence over `worth-store`.
//!
//! ```
//! use std::sync::Arc;
//! use worth_authz::FieldPolicy;
//! use worth_id::{HomeId, SchemaAspectId, ScopeKey, TableId};
//! use worth_relational::{AspectDecl, Home, HomeConfig, Schema, MAIN};
//! use worth_store::{RamDisk, RamMedia};
//! use worth_value::{ManualClock, Timestamp, Value};
//!
//! let (item, weight) = (TableId::new(1), SchemaAspectId::new(1));
//! let schema = Schema::builder().table(item).aspect(AspectDecl::fields(weight, item, &[FieldPolicy::Open])).build()?;
//! let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(0)));
//! let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock);
//! let (home, _) = Home::open(RamMedia::new(&RamDisk::new()), schema, config)?;
//! let (parcel, receipt) = home.act(MAIN, |tx| {
//!     let parcel = tx.create(item, 0, ScopeKey::new(1))?;
//!     tx.put(parcel, weight, vec![Value::Int(7)])?;
//!     Ok(parcel)
//! })?;
//! assert!(receipt.changed());
//! assert_eq!(home.begin(MAIN, None)?.get(parcel, weight)?, Some(vec![Value::Int(7)]));
//! # Ok::<(), worth_relational::Error>(())
//! ```

#![forbid(unsafe_code)]

mod commit;
mod constraints;
mod derived;
mod effects;
mod error;
mod git;
mod home;
mod indexes;
mod kernel;
mod lifecycle;
mod naming;
mod pages;
mod rows;
mod schema;
mod time;
mod view;
mod walks;

pub use commit::{
    CommitStage, DelegatedChange, FieldReader, FieldWrites, ObservationRevision, StagedBlobId, Tx,
    MAIN,
};
pub use constraints::{grant_named, ForkGrantCeiling, InitialOwner};
pub use derived::DerivedReport;
pub use effects::record::{EffectRecord, ReplayEffects};
pub use effects::{
    DriverOutcome, EffectIntent, EffectPayload, EffectPin, EffectRetry, EffectState,
    IdempotencyKey, Inbound, ReconcileOutcome, AUDIT_DESTINATION,
};
pub use error::{ConflictReason, Error};
pub use git::{
    transition, BranchRef, CommitKind, CommitMeta, ConflictKind, DurabilityPolicy,
    ExpectedHeadToken, MergeConflict, MergeDecision, Movement, Resolutions, Sharing, Side,
    MAX_COMMIT_SUMMARY,
};
pub use home::{
    audit_publications, authority_marks, inspect_checkpoint, inspect_prefix, recovery_lineage,
    recovery_release, ActionPlan, ActionReadiness, ApprovalOutcome, ApprovalProgress, AuditEvent,
    AuditPublication, AuditWrite, BlobUpload, Bookmark, BreakGlassAudit, BreakGlassReason,
    BreakGlassRequest, CheckpointReport, CommitNote, CommitOutcome, DeleteNote, Dispatch,
    Divergence, DriveReport, EffectDriver, Elevation, EntryWatch, Fired, ForkNote, ForkPlan,
    ForkProtection, GateReadiness, HistoryLine, Home, HomeConfig, HomeRecords, KeyedOutcome,
    KeyedRun, LiveChange, MergeLanding, MergeOptions, MergePreview, MergeReadiness, OpenReport,
    Polled, PostureChange, PostureWatch, PrefixReport, Probe, ProviderAttempt, ProviderFence,
    ReadinessReason, Receipt, ReconciliationStatus, ReconciliationWatch, RecordChange,
    RecordedAccount, ReplayAs, Replica, ReplicaGrant, ReplicaStatus, RetainedEffects, SessionHold,
    Subscription, MAX_BREAK_GLASS_REASON, MAX_BREAK_GLASS_TTL,
};
pub use indexes::{Arena, IndexQuery, KeyProbe};
pub use lifecycle::{
    BranchPrecondition, CommitLifecycle, CommitStageSpec, ConflictSurface, EditConflict,
    EntityLifecycle, EntityStageSpec, Fence, HolderCensus, HomeLifecycle, HomeOperation,
    HomeStageSpec, NameStanding, PolicyCheck, PrincipalPolicy, ProtectionCheck, Publication,
    Restoration, SourceRead, Writability,
};
pub use naming::{
    Birth, EntityName, GroupName, GroupPart, Lineage, LineageOp, MergePosture, NameHolder,
    NameInput, NameKind, NameSelection, NameSpec, NamingBatch, OfEntity, OfGroup, OfRelation,
    PersistentName, RelationEdge, RelationName, ResolvedName, SplitPosture,
};
pub use pages::{Incoming, Outgoing, PageCodec, PagedTreeStore};
pub use rows::{cluster_of, LeaseState, LeaseState as LeaseGrant, PRESENCE};
pub use rows::{EffectDisposition, EffectPosture, SchedulePosture};
pub use schema::{
    ApprovalDecl, ApprovalTouch, AspectDecl, AspectMerge, BranchPolicyDecl, ChangeInputs,
    ChangedRow, DerivedDecl, DerivedOutput, DerivedReads, ExtractInput, Extractor, FollowHop,
    GateDecl, GateLanding, GateReads, GateRefusal, IndexDecl, InvariantChanges, InvariantDecl,
    InvariantFollow, InvariantRefusal, InvariantScope, InvariantSetDigest, ManualField,
    ManualSides, NamingScheme, OwnerEdge, Producer, RefMove, RelationDecl, RolloutPosture,
    RowBefore, Schema, SchemaBuilder, ScopedRow, SplitLabel, UniqueDecl, Unproduced, WalkDirection,
    MAX_FOLLOW_HOPS, MAX_FOLLOW_NODES,
};
pub use time::{tick_of, Occurrence, ScheduleSpec};
pub use view::{
    AuthorityPosture, CausalField, CommitLog, DerivedCauseTree, DisclosedCommit, DisclosedFields,
    EntityLineage, FieldMerge, ImpactReport, LandedEdge, LandedRow, ReadView, Reader,
    RevealRequest, RowDiff, Select, StepUp, WatchFootprint,
};
pub use walks::{WalkLimit, Walked};
pub use worth_ptree::Aabb;
pub use worth_signal::CausalBudget;
