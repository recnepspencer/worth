//! Named branches, immutable tags and the protection of both.
//!
//! World owns every reference here: a branch and a tag are product references
//! of the Home, and their protection is judged where the reference moves or
//! ends. This module decides who may ask.
//!
//! ```
//! use worth_query_host::{facade::branches::*, InstallableProgram, Session};
//!
//! fn release<P: InstallableProgram>(admin: &Session<'_, P>) -> Result<(), BranchDenial> {
//!     let branches = admin.branches();
//!     let main = admin.branch();
//!     branches.set_protection(
//!         main,
//!         BranchProtection::protected()
//!             .forbid_direct_writes()
//!             .forbid_delete()
//!             .require_merge_ability(),
//!     )?;
//!     let head = branches.observe(main)?;
//!     let draft = branches.create_branch(main, &BranchName::new("counsel/redline-1")?, head.revision())?;
//!     branches.tag_frontier(&TagName::try_new("release/v12").map_err(BranchDenial::Name)?)?;
//!     branches.fast_forward(draft.branch(), draft.revision())?;
//!     Ok(())
//! }
//! ```

mod audit_trail;
mod authorization;
mod authorization_impact;
mod capabilities;
mod catalog;
mod change_stream;
mod custody;
mod decision;
mod denial;
mod disclosure;
mod environment_listing;
mod impact_preview;
pub mod inspect;
mod live_graph;
mod merge;
mod name;
mod patch;
mod promotion;
mod protection;
mod reach;
mod recomputation;
mod reference;
mod review;
mod tags;
mod watch;
mod workspace_step;

pub use audit_trail::BranchAuditOperation;
pub use authorization::{BranchAbility, BranchAuthorization};
pub use capabilities::BranchCapabilitySummary;
pub use catalog::{BranchEntry, BranchPage};
pub(crate) use decision::digest as reference_move_digest;
pub(crate) use decision::{authorize_blob_staging, blob_principal};
pub use denial::BranchDenial;
pub use environment_listing::{EnvironmentForkEntry, EnvironmentForkPage};
pub use impact_preview::MergeImpactQuery;
pub use live_graph::{
    BranchLiveGraph, BranchLiveObservation, BranchReadingDelivery, BranchReadingWatch,
    BranchReadingWatchDenial,
};
pub use live_graph::{
    BranchSignalComparison, BranchSignalComparisonDenial, BranchSignalRoot, SignalReadingInputs,
    SignalReadingTopology, WorthQuerySignalReadingEvaluator,
};
pub use merge::MergeOutcome;
pub use name::{BranchName, ProductRevision};
pub use patch::{CherryPickOptions, PatchOutcome};
pub use promotion::{PromotionFate, PromotionKey, PromotionSettlement};
pub use recomputation::{MergeRecomputation, RecomputedOutput, RecomputedOutputs, UnsettledOutput};
pub use reference::{RefSpec, ResolvedRef};
pub(in crate::application_home) use review::REVIEW_BRANCH_PREFIX;
pub use review::{
    ApprovedMerge, BranchRequestKey, CommitProvenance, CommitProvenanceKind, CompleteRefused,
    FieldResolution, LifecycleConflict, MaterializedReview, MergeConflict, MergeOccurrenceState,
    MergeProposal, MergeReviewId, MergeSession, NamingResolution, Open, ProposeOutcome,
    RelationConflict, Resolved, ResumedReview, ReviewArchive, ReviewArchiveDigest,
    UnresolvedConflict, BRANCH_REQUEST_KEY_MAXIMUM_BYTES,
};
pub use tags::FrontierTagging;
pub use watch::{BranchCatalogEvent, BranchCatalogWatch, BRANCH_AUDIT_PAGE_MAXIMUM};
pub(crate) use workspace_step::labels::settle_commit;
pub(crate) use workspace_step::{
    admit_workspace_head_read, cursor as workspace_cursor, step as workspace_step,
    step_to_cut as workspace_step_to_cut, StepCut, StepWay,
};
pub use worth_query_execution::facade::application_home_integration::{
    WorthQueryChangeCheckpoint, WorthQueryChangeStreamDenial, WorthQueryChangeStreamPage,
};
pub use worth_query_execution::facade::branch_merge::{
    AspectValue, ComparatorVerdict, ConcurrentRule, CustomPolicyLaws, InvalidMergeReview,
    PersistentNameKey as NamingKey, Sign, SignedDelta, WorkflowDivergence, WorkflowEvidenceCause,
    WorkflowHistoryChange as WorkflowChange, WorkflowMergeSide as MergeSide,
    WorthQueryAppliedPolicy as AppliedPolicy, WorthQueryAuthorityChange as AuthorityChange,
    WorthQueryAuthorizationImpact as AuthorizationImpact,
    WorthQueryBranchMergeDenial as MergeDenial, WorthQueryComparedValues as ComparedValues,
    WorthQueryConflictKind as ConflictKind, WorthQueryConflictReviewDigest as ConflictReviewDigest,
    WorthQueryConflictReviewPacket as ConflictReviewPacket,
    WorthQueryConflictSubject as ConflictSubject, WorthQueryConflictValues as ConflictValues,
    WorthQueryCounterTerm as CounterTerm, WorthQueryCounterTerms as CounterTerms,
    WorthQueryCustomPolicyIdentity as CustomPolicyIdentity,
    WorthQueryDerivedOutput as DerivedOutput, WorthQueryDiffCursor as DiffCursor,
    WorthQueryDiffPage as DiffPage, WorthQueryDisclosureScope as DisclosureScope,
    WorthQueryEvidenceConflict as EvidenceConflict, WorthQueryImpactedRead as ImpactedRead,
    WorthQueryLifecycleResolution as LifecycleResolution,
    WorthQueryMemberDecision as MemberDecision, WorthQueryMergeComparator as MergeComparator,
    WorthQueryMergeConflict as MergePreviewConflict, WorthQueryMergeDecision as MergeDecision,
    WorthQueryMergeImpact as MergeImpact, WorthQueryMergePolicies as MergePolicies,
    WorthQueryMergePreview as MergePreview, WorthQueryMergeReview as MergeReview,
    WorthQueryMergedColumn as MergedColumn, WorthQueryMergedEntity as MergedEntity,
    WorthQueryNamingChange as NamingChange,
    WorthQueryNamingResolutionPosture as NamingResolutionPosture,
    WorthQueryPatchParent as CherryPickParent, WorthQueryPreviewOutcome as PreviewOutcome,
    WorthQueryRecordChange as RecordChange, WorthQueryRecordValues as RecordValues,
    WorthQueryRelationResolution as RelationResolution, WorthQueryResolvedSide as ResolvedSide,
    WorthQueryReviewDigest as ReviewDigest, WorthQueryReviewHeads as ReviewHeads,
    WorthQueryReviewPacket as ReviewPacket, WorthQuerySecretSides as SecretSides,
    WorthQuerySemanticChange as SemanticChange, WorthQuerySemanticDiff as SemanticDiff,
    WorthQuerySetDiscipline as SetDiscipline, WorthQueryUnportableSource as UnportableSource,
    WorthQueryViolatedRule as ViolatedRule,
    WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION as CONFLICT_REVIEW_PACKET_VERSION,
    WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION_TAG as CONFLICT_REVIEW_PACKET_VERSION_TAG,
    WORTH_QUERY_REVIEW_PACKET_VERSION as REVIEW_PACKET_VERSION,
};
pub use worth_runtime_world::facade::{
    BranchProtection, BranchProtectionDenial, BranchProtectionState,
    CompositeCommitIdentity as CommitId, FrontierTag, HomeFrontierId, TagName,
};

pub(crate) use protection::admit_branch_from;
pub(crate) use tags::tagged_branch;

pub(crate) use crate::application_home::HomeUndoStepLabel;
