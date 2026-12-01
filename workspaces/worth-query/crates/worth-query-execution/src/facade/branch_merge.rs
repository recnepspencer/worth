//! What a program declares about merging, and what a diff or merge answers.
pub use crate::domain_computation::primary_graph::product_operation::branch_merge::{
    ComparatorVerdict, ConcurrentRule, CustomPolicyLaws, WorthQueryBranchMergeDenial,
    WorthQueryComparedValues, WorthQueryConflictKind, WorthQueryConflictSubject,
    WorthQueryCustomPolicyIdentity, WorthQueryDiffCursor, WorthQueryDiffPage,
    WorthQueryDisclosureScope, WorthQueryMergeComparator, WorthQueryMergeConflict,
    WorthQueryMergeOutcome, WorthQueryMergePolicies, WorthQueryMergePreview,
    WorthQueryMergedColumn, WorthQueryMergedEntity, WorthQueryPatchOutcome, WorthQueryPatchParent,
    WorthQueryPatchUse, WorthQueryPatchedCommit, WorthQueryPreviewOutcome, WorthQueryRecordChange,
    WorthQuerySemanticChange, WorthQuerySemanticDiff, WorthQuerySetDiscipline,
    WorthQueryViolatedRule,
};
