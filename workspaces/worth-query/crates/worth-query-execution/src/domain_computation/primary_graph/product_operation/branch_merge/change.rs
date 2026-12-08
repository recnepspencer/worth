//! One change between two commits, or one a merge makes.
use worth_foundational::facade::AspectValue;
use worth_foundational::facade::SecretFieldSummary;
use worth_relational::facade::lineage::PersistentNameKey;

use super::conflict::{WorthQueryMergedColumn, WorthQueryMergedEntity};
use super::explained::{WorthQueryMemberDecision, WorthQueryMergeDecision, WorthQueryRecordValues};
use crate::domain_computation::primary_graph::workflow::merge::WorkflowHistoryChange;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WorthQueryRecordChange {
    Added,
    Removed,
    /// A relation now joins other records.
    Moved,
}

/// An admitted change to a persistent lineage.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub enum WorthQueryNamingChange {
    Bound,
    Ended,
    Rebound,
    SplitInto { successors: Vec<PersistentNameKey> },
    MergedInto { successor: PersistentNameKey },
    GroupRepartitioned,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub enum WorthQuerySemanticChange {
    Entity {
        entity: WorthQueryMergedEntity,
        change: WorthQueryRecordChange,
        /// Everything the record is created with, or held when it was removed.
        values: WorthQueryRecordValues,
    },
    Field {
        entity: WorthQueryMergedEntity,
        column: WorthQueryMergedColumn,
        before: Option<AspectValue>,
        after: Option<AspectValue>,
        /// How a merge decided it. Absent from a diff, which decides nothing.
        decision: Option<WorthQueryMergeDecision>,
    },
    SecretField {
        entity: WorthQueryMergedEntity,
        column: WorthQueryMergedColumn,
        before: Option<SecretFieldSummary>,
        after: Option<SecretFieldSummary>,
        decision: Option<WorthQueryMergeDecision>,
    },
    Relation {
        relation: String,
        from: WorthQueryMergedEntity,
        to: WorthQueryMergedEntity,
        change: WorthQueryRecordChange,
        /// How a merge decided it. Absent from a diff, which decides nothing.
        decision: Option<WorthQueryMemberDecision>,
    },
    RelationField {
        relation: Option<worth_relational::facade::identity::RelationId>,
        kind: String,
        from: WorthQueryMergedEntity,
        to: WorthQueryMergedEntity,
        column: WorthQueryMergedColumn,
        before: Option<AspectValue>,
        after: Option<AspectValue>,
        decision: Option<WorthQueryMergeDecision>,
    },
    /// Visible only with full-product disclosure.
    Naming {
        name: PersistentNameKey,
        change: WorthQueryNamingChange,
    },
    /// A workflow instance, or a workflow's definitions, changed. An instance is
    /// carried with everything it recorded.
    Workflow {
        /// What the workflow's definitions are published under.
        workflow: String,
        /// What the instance is about. Absent for a change of definitions.
        subject: Option<WorthQueryMergedEntity>,
        change: WorkflowHistoryChange,
    },
}
