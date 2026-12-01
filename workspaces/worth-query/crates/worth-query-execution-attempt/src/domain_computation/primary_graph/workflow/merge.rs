//! The workflow engine's part in merging two branches.
//!
//! An instance's history is contiguous, its facts are immutable and its approvals
//! rest on what their evidence read. So an instance merges whole: one side's
//! history, or a conflict. No field of it is ever reconciled.
//!
//! The revisions an approval and its evidence were stamped with are the issuing
//! owner's, and a merge rewrites none of them. What a merge itself wrote has a
//! revision of its own, so evidence about it is collected again on the target.
pub mod evidence;
pub mod history;
pub mod instance;
pub mod participant;
pub mod scope;
pub mod view;

pub use history::{scope_changes, WorkflowHistoryChange};
pub use instance::{WorkflowInstanceNames, WorkflowInstances};
pub use participant::{
    WorkflowDecision, WorkflowMergeParticipant, WorkflowMergedRecords, WorkflowPatchUse,
};
pub use scope::{complete_scopes, group_touches, WorkflowScope, WorkflowTouch};
pub use view::WorkflowView;

use worth_relational::facade::identity::EntityId;

/// Why the workflow engine decides nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowMergeDenial {
    /// A commit the decision reads is no longer retained.
    HistoryUnavailable,
    RecordUnreadable,
    /// An operation of the instance is in its owner's custody. It settles on the
    /// branch that issued it, so no other branch can take the instance over yet.
    OperationUnsettled {
        instance: EntityId,
    },
    /// The change would take back what a workflow recorded.
    HistoryCannotRewind,
}
