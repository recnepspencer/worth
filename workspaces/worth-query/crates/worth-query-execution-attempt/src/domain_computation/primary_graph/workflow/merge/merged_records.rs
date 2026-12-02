//! Authored reconciliation supplies the record images a workflow depends on.
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational::facade::identity::EntityId;

use super::WorkflowMergeDenial;

/// What the merge makes of the records a workflow is about.
pub trait WorkflowMergedRecords {
    /// Whether the merged records hold this one, under this identity.
    fn holds(&self, record: EntityId) -> Result<bool, WorkflowMergeDenial>;

    /// Whether no side holds this record under another identity.
    fn one_identity(&self, record: EntityId) -> bool;

    /// The field image selected by authored reconciliation. The outer option
    /// distinguishes an unavailable projection from a field selected absent.
    fn field(
        &self,
        record: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<Option<Option<AspectValue>>, WorkflowMergeDenial>;
}
