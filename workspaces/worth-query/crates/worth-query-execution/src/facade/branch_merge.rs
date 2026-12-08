//! What a program declares about merging, and what a diff or merge answers.
pub use crate::domain_computation::primary_graph::product_operation::branch_merge::{
    ComparatorVerdict, ConcurrentRule, CustomPolicyLaws, DeclaredColumnOwner, DeclaredColumnPolicy,
    DeclaredColumnPolicySummary, DeclaredSetPolicySummary, InvalidMergeReview,
    MergePoliciesDescription, Sign, SignedDelta, WorthQueryAppliedPolicy,
    WorthQueryAuthorityChange, WorthQueryAuthorizationImpact, WorthQueryBranchMergeDenial,
    WorthQueryComparedValues, WorthQueryConflictKind, WorthQueryConflictReviewDigest,
    WorthQueryConflictReviewPacket, WorthQueryConflictSubject, WorthQueryConflictValues,
    WorthQueryCounterTerm, WorthQueryCounterTerms, WorthQueryCustomPolicyIdentity,
    WorthQueryDerivedOutput, WorthQueryDiffCursor, WorthQueryDiffPage, WorthQueryDisclosureScope,
    WorthQueryEvidenceConflict, WorthQueryImpactReads, WorthQueryImpactedRead,
    WorthQueryLifecycleResolution, WorthQueryMemberDecision, WorthQueryMergeComparator,
    WorthQueryMergeConflict, WorthQueryMergeDecision, WorthQueryMergeImpact,
    WorthQueryMergeOutcome, WorthQueryMergePolicies, WorthQueryMergePreview,
    WorthQueryMergeResolutions, WorthQueryMergeReview, WorthQueryMergeReviewMismatch,
    WorthQueryMergedColumn, WorthQueryMergedEntity, WorthQueryNamingChange,
    WorthQueryNamingResolutionPosture, WorthQueryPatchOutcome, WorthQueryPatchParent,
    WorthQueryPatchUse, WorthQueryPatchedCommit, WorthQueryPreviewOutcome, WorthQueryRecordChange,
    WorthQueryRecordValues, WorthQueryRecordedResolution, WorthQueryRelationResolution,
    WorthQueryResolutionChoice, WorthQueryResolutionKind, WorthQueryResolvedSide,
    WorthQueryReviewDigest, WorthQueryReviewHeads, WorthQueryReviewPacket, WorthQuerySecretSides,
    WorthQuerySemanticChange, WorthQuerySemanticDiff, WorthQuerySetDiscipline,
    WorthQueryTransportedReview, WorthQueryUnportableSource, WorthQueryUnresolvableConflict,
    WorthQueryViolatedRule, WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION,
    WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION_TAG, WORTH_QUERY_REVIEW_PACKET_VERSION,
};
pub use crate::domain_computation::primary_graph::workflow::merge::{
    WorkflowDivergence, WorkflowEvidenceCause, WorkflowHistoryChange, WorkflowMergeSide,
};
pub use worth_foundational::facade::AspectValue;

pub use worth_relational::facade::lineage::PersistentNameKey;
