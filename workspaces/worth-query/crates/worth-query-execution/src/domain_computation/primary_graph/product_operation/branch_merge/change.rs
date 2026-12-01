//! One change between two commits, or one a merge makes.
use worth_foundational::facade::AspectValue;

use super::conflict::{WorthQueryMergedColumn, WorthQueryMergedEntity};
use super::explained::{WorthQueryMemberDecision, WorthQueryMergeDecision, WorthQueryRecordValues};
use crate::domain_computation::primary_graph::workflow::merge::WorkflowHistoryChange;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryRecordChange {
    Added,
    Removed,
    /// A relation now joins other records.
    Moved,
}

#[derive(Clone, Debug, Eq, PartialEq)]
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
    Relation {
        relation: String,
        from: WorthQueryMergedEntity,
        to: WorthQueryMergedEntity,
        change: WorthQueryRecordChange,
        /// How a merge decided it. Absent from a diff, which decides nothing.
        decision: Option<WorthQueryMemberDecision>,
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
