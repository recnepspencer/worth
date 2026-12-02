//! What a merge's answers are called, for a program and for a reader.
use std::fmt;

use worth_foundational::facade::AspectValue;

use super::conflict::{
    WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryMergedColumn,
    WorthQueryMergedEntity,
};
use super::explained::WorthQueryAppliedPolicy;

impl WorthQueryConflictKind {
    /// A code that does not change with the kind's name.
    pub const fn code(self) -> &'static str {
        match self {
            Self::BothModified => "both_modified",
            Self::ValueConflict => "value_conflict",
            Self::ConcurrentAddRemove => "concurrent_add_remove",
            Self::ModifyDelete => "modify_delete",
            Self::DeleteModify => "delete_modify",
            Self::CreateCreateIdentity => "create_create_identity",
            Self::EndpointRetired => "endpoint_retired",
            Self::PostMergeInvariant => "post_merge_invariant",
            Self::NamingConflict => "naming_conflict",
            Self::CapabilityRequired => "capability_required",
            Self::WorkflowEvidenceStale => "workflow_evidence_stale",
            Self::RebacGrantStale => "rebac_grant_stale",
            Self::WorkflowDiverged => "workflow_diverged",
        }
    }
}

impl WorthQueryConflictSubject {
    /// A code that does not change with the subject's name.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Field { .. } => "field",
            Self::Relation { .. } => "relation",
            Self::RelationField { .. } => "relation_field",
            Self::EntityLifecycle { .. } => "entity_lifecycle",
            Self::Invariant { .. } => "invariant",
            Self::Workflow { .. } => "workflow",
            Self::WorkflowEvidence { .. } => "workflow_evidence",
            Self::Naming { .. } => "naming",
            Self::Capability { .. } => "capability",
        }
    }
}

impl fmt::Display for WorthQueryConflictKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::BothModified => "both sides changed it",
            Self::ValueConflict => "both sides changed this relation field",
            Self::ConcurrentAddRemove => "one side added it and the other removed it",
            Self::ModifyDelete => "the target changed what the source removed",
            Self::DeleteModify => "the target removed what the source changed",
            Self::CreateCreateIdentity => "each side created it apart",
            Self::EndpointRetired => "a record it joins was removed",
            Self::PostMergeInvariant => "the merged records violate a rule",
            Self::NamingConflict => "both sides named it",
            Self::CapabilityRequired => "the merge needs an ability",
            Self::WorkflowEvidenceStale => "evidence of a workflow would not stand",
            Self::RebacGrantStale => "the grant an approval rests on changed on the other side",
            Self::WorkflowDiverged => "each side has a workflow of its own",
        })
    }
}

impl WorthQueryAppliedPolicy {
    /// A code that does not change with the policy's name.
    pub const fn code(self) -> &'static str {
        match self {
            Self::FailOnConflict => "fail_on_conflict",
            Self::MonotonicCounter => "monotonic_counter",
            Self::Custom(_) => "custom",
            Self::UnionOnlySet => "union_only_set",
            Self::TombstonedSet(_) => "tombstoned_set",
        }
    }
}

impl fmt::Display for WorthQueryAppliedPolicy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FailOnConflict => formatter.write_str("fail on conflict"),
            Self::MonotonicCounter => formatter.write_str("counter"),
            Self::Custom(policy) => write!(formatter, "{} v{}", policy.name, policy.version),
            Self::UnionOnlySet => formatter.write_str("set that only grows"),
            Self::TombstonedSet(_) => formatter.write_str("set"),
        }
    }
}

impl fmt::Display for WorthQueryMergedColumn {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.field())
    }
}

impl fmt::Display for WorthQueryMergedEntity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.kind().unwrap_or("record"))?;
        let Some(key) = self.key() else {
            return Ok(());
        };
        match key {
            AspectValue::Bool(key) => write!(formatter, " {key}"),
            AspectValue::Int8(key) => write!(formatter, " {key}"),
            AspectValue::Int16(key) => write!(formatter, " {key}"),
            AspectValue::Int32(key) => write!(formatter, " {key}"),
            AspectValue::Int64(key) => write!(formatter, " {key}"),
            AspectValue::UInt8(key) => write!(formatter, " {key}"),
            AspectValue::UInt16(key) => write!(formatter, " {key}"),
            AspectValue::UInt32(key) => write!(formatter, " {key}"),
            AspectValue::UInt64(key) => write!(formatter, " {key}"),
            key => match key.raw_text() {
                Some(key) => write!(formatter, " {key}"),
                // A key of another form has no one spelling.
                None => Ok(()),
            },
        }
    }
}

#[cfg(test)]
#[path = "readable_subject_code_tests.rs"]
mod subject_code_tests;
