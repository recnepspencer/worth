//! Reading what made a commit, and where a merge into a branch stands.

use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_runtime_world::facade::CompositeCommitIdentity;
use worth_store_application::{HomeCommitProvenanceKind, HomeMergeOccurrence};

use super::super::decision::operate;
use super::super::{BranchAbility, BranchDenial, ProductRevision};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

/// What made a commit, beside a direct write.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CommitProvenanceKind {
    Merge,
    CherryPick,
    Revert,
    Promote,
    /// An undone merge, applied again under new identities.
    Reapply,
}

/// A settled commit and the commit it came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitProvenance {
    pub kind: CommitProvenanceKind,
    pub revision: ProductRevision,
    /// The merged head, the picked or reverted commit, the promoted fork head,
    /// or the reapplied undo, by its ordinal in the Home's history.
    pub origin: u64,
}

/// Where one merge into a branch stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeOccurrenceState {
    Active,
    /// A revert of it stands on the branch.
    Undone {
        undo_commit: u64,
    },
    /// It was applied again under new identities.
    Reapplied {
        reapply_commit: u64,
    },
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// What made `commit` of `branch`, where a merge, pick, revert, promotion or
    /// reapplication did.
    pub fn commit_provenance(
        &self,
        branch: WorthQueryProductBranch,
        commit: &CompositeCommitIdentity,
    ) -> Result<Option<CommitProvenance>, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let made = operation
                .custody()
                .provenance(branch.occurrence_ordinal(), commit.ordinal())?;
            Ok(made.map(|made| CommitProvenance {
                kind: match made.kind {
                    HomeCommitProvenanceKind::Merge => CommitProvenanceKind::Merge,
                    HomeCommitProvenanceKind::CherryPick => CommitProvenanceKind::CherryPick,
                    HomeCommitProvenanceKind::Revert => CommitProvenanceKind::Revert,
                    HomeCommitProvenanceKind::Promote => CommitProvenanceKind::Promote,
                    HomeCommitProvenanceKind::Reapply => CommitProvenanceKind::Reapply,
                },
                revision: ProductRevision(made.revision),
                origin: made.origin,
            }))
        })
    }

    /// Where the merge `merge_commit` made on `branch` stands. None of a commit no
    /// merge or promotion made.
    pub fn merge_occurrence(
        &self,
        branch: WorthQueryProductBranch,
        merge_commit: &CompositeCommitIdentity,
    ) -> Result<Option<MergeOccurrenceState>, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let occurrence = operation
                .custody()
                .occurrence(branch.occurrence_ordinal(), merge_commit.ordinal())?;
            Ok(occurrence.map(|occurrence| match occurrence {
                HomeMergeOccurrence::Active => MergeOccurrenceState::Active,
                HomeMergeOccurrence::Undone { undo_commit } => {
                    MergeOccurrenceState::Undone { undo_commit }
                }
                HomeMergeOccurrence::Reapplied { reapply_commit } => {
                    MergeOccurrenceState::Reapplied { reapply_commit }
                }
            }))
        })
    }
}
