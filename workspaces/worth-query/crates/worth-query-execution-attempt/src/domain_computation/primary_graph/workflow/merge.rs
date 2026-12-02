//! The workflow engine's part in merging two branches.
//!
//! An instance's history is contiguous, its facts are immutable and its approvals
//! rest on what their evidence read. So an instance merges whole: one side's
//! history, or a conflict. No field of it is ever reconciled.
//!
//! The revisions an approval and its evidence were stamped with are the issuing
//! owner's, and a merge rewrites none of them. What a merge itself wrote has a
//! revision of its own, so evidence about it is collected again on the target. It
//! is not a change of it: evidence is compared by what it read.
pub mod evidence;
pub mod history;
pub mod instance;
mod merged_records;
mod names;
pub mod participant;
pub mod scope;
pub mod view;

pub use evidence::{WorkflowEvidenceCause, WorkflowMergeSide, WorkflowStaleEvidence};
pub use history::{scope_changes, WorkflowHistoryChange};
pub use instance::{WorkflowInstanceNames, WorkflowInstances};
pub use merged_records::WorkflowMergedRecords;
pub use participant::{
    WorkflowDecision, WorkflowDivergence, WorkflowMergeParticipant, WorkflowPatchUse,
    WorkflowRefusal,
};
pub use scope::{complete_scopes, group_touches, WorkflowScope, WorkflowTouch};
pub use view::WorkflowView;

/// Why the workflow engine reads nothing to decide by.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowMergeDenial {
    /// A commit the decision reads is no longer retained.
    HistoryUnavailable,
    RecordUnreadable,
}
