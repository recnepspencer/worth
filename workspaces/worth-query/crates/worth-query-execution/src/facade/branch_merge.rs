//! What a program declares about merging, and what a diff or merge answers.
pub use crate::domain_computation::primary_graph::product_operation::branch_merge::{
    ComparatorVerdict, ConcurrentRule, CustomPolicyLaws, Sign, SignedDelta,
    WorthQueryAppliedPolicy, WorthQueryBranchMergeDenial, WorthQueryComparedValues,
    WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryConflictValues,
    WorthQueryCounterTerm, WorthQueryCounterTerms, WorthQueryCustomPolicyIdentity,
    WorthQueryDiffCursor, WorthQueryDiffPage, WorthQueryDisclosureScope, WorthQueryMemberDecision,
    WorthQueryMergeComparator, WorthQueryMergeConflict, WorthQueryMergeDecision,
    WorthQueryMergeOutcome, WorthQueryMergePolicies, WorthQueryMergePreview,
    WorthQueryMergedColumn, WorthQueryMergedEntity, WorthQueryPatchOutcome, WorthQueryPatchParent,
    WorthQueryPatchUse, WorthQueryPatchedCommit, WorthQueryPreviewOutcome, WorthQueryRecordChange,
    WorthQueryRecordValues, WorthQuerySemanticChange, WorthQuerySemanticDiff,
    WorthQuerySetDiscipline, WorthQueryViolatedRule,
};
pub use crate::domain_computation::primary_graph::workflow::merge::WorkflowHistoryChange;
