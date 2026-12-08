//! Reading what made a commit, and where a merge into a branch stands.

use crate::application_home::{HomeCommitProvenanceKind, HomeMergeOccurrence};
use worth_query_execution::facade::application_home_integration::observe_branch_revision;
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_runtime_world::facade::{CompositeCommitIdentity, CompositeCommitIdentity as CommitId};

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
    /// or the reapplied undo.
    pub origin: CommitId,
}

/// Where one merge into a branch stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeOccurrenceState {
    Active,
    /// A revert of the commit carrying it stands on the branch.
    Undone {
        undo_commit: CommitId,
    },
    /// It was applied again under new identities, by this commit.
    Reapplied {
        reapply_commit: CommitId,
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
            let target = operation.observe(branch)?;
            operation.reconcile_provenance(&target)?;
            let ordinal = branch.occurrence_ordinal();
            let made = operation.custody().provenance(ordinal, commit.ordinal())?;
            let Some(made) = made else {
                return Ok(None);
            };
            let revision = ProductRevision(made.revision);
            let settled = observe_branch_revision(
                operation.graph,
                operation.execution,
                branch,
                made.revision,
            )?;
            let origin = settled
                .merged_source()
                .copied()
                .or(settled.patched().map(|(patched, _)| patched))
                .ok_or(BranchDenial::ReviewUnreadable)?;
            Ok(Some(CommitProvenance {
                kind: match made.kind {
                    HomeCommitProvenanceKind::Merge => CommitProvenanceKind::Merge,
                    HomeCommitProvenanceKind::CherryPick => CommitProvenanceKind::CherryPick,
                    HomeCommitProvenanceKind::Revert => CommitProvenanceKind::Revert,
                    HomeCommitProvenanceKind::Promote => CommitProvenanceKind::Promote,
                    HomeCommitProvenanceKind::Reapply => CommitProvenanceKind::Reapply,
                },
                revision,
                origin,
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
            let target = operation.observe(branch)?;
            operation.reconcile_provenance(&target)?;
            let ordinal = branch.occurrence_ordinal();
            let occurrence = operation
                .custody()
                .occurrence(ordinal, merge_commit.ordinal())?;
            let commit = |at| operation.commit_of(ordinal, at);
            Ok(match occurrence {
                None => None,
                Some(HomeMergeOccurrence::Active) => Some(MergeOccurrenceState::Active),
                Some(HomeMergeOccurrence::Undone { undo_commit }) => {
                    Some(MergeOccurrenceState::Undone {
                        undo_commit: commit(undo_commit)?,
                    })
                }
                Some(HomeMergeOccurrence::Reapplied { reapply_commit }) => {
                    Some(MergeOccurrenceState::Reapplied {
                        reapply_commit: commit(reapply_commit)?,
                    })
                }
            })
        })
    }
}
