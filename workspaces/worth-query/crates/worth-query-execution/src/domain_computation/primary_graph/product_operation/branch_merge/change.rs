//! One change between two commits, or one a merge makes.
use worth_foundational::facade::AspectValue;

use super::conflict::{WorthQueryMergedColumn, WorthQueryMergedEntity};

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
    },
    Field {
        entity: WorthQueryMergedEntity,
        column: WorthQueryMergedColumn,
        before: Option<AspectValue>,
        after: Option<AspectValue>,
    },
    Relation {
        relation: String,
        from: WorthQueryMergedEntity,
        to: WorthQueryMergedEntity,
        change: WorthQueryRecordChange,
    },
}
