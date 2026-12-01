//! What made each settled commit, and where each merge into a branch stands.
//!
//! Reverting a merge undoes it; the merged commits stay in the target's
//! history, so merging the same source again would look already done and
//! silently keep its changes out. The undone state is therefore consulted
//! before a merge is taken for already current, and applying it again is an
//! explicit choice that mints new identities.

use worth_proof::ReferenceMoveKind;
use worth_query_execution::facade::application_home_integration::{
    home_product_branch, merge_bases, observe_branch_revision, patch_branch,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryPatchOutcome, WorthQueryPatchParent, WorthQueryPatchUse, WorthQueryPatchedCommit,
};
use worth_runtime_world::facade::{CompositeCommitIdentity, ProductBranchObservation};
use worth_store_application::{HomeCommitProvenance, HomeCommitProvenanceKind};

use super::super::decision::BranchOperation;
use super::super::{BranchDenial, MergeOutcome, ProductRevision};
use crate::program::InstallableProgram;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// The undo of a merge into `target` that `source` already holds: its source
    /// is `source`'s head or one of its ancestors.
    pub(in crate::application_home::branch_catalog) fn undone_merge(
        &self,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<Option<u64>, BranchDenial> {
        let branch = target.lifecycle_incarnation().ordinal();
        let undone = self.custody().undone_merges(branch)?;
        if undone.is_empty() {
            return Ok(None);
        }
        let head = source.selected_commit().ordinal();
        let bases: Vec<u64> = merge_bases(self.graph, self.execution, target, source)?
            .iter()
            .map(CompositeCommitIdentity::ordinal)
            .collect();
        Ok(undone
            .into_iter()
            .find(|(merged, _)| merged.origin == head || bases.contains(&merged.origin))
            .map(|(_, reverting)| reverting))
    }

    /// Refuse a merge whose source stands undone on the target, unless the
    /// caller chose to apply that undone merge again.
    pub(in crate::application_home::branch_catalog) fn refuse_undone_merge(
        &self,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<(), BranchDenial> {
        match self.undone_merge(target, source)? {
            Some(undo_commit) => Err(BranchDenial::PreviouslyUndoneMerge { undo_commit }),
            None => Ok(()),
        }
    }

    /// Apply again the merge `undo_commit` undid on `target`, as a revert of the
    /// undo: one new commit, under new identities.
    pub(in crate::application_home::branch_catalog) fn reapply_undone(
        &self,
        target: &ProductBranchObservation,
        undo_commit: u64,
    ) -> Result<MergeOutcome, BranchDenial> {
        let branch = target.lifecycle_incarnation().ordinal();
        let reverting = self.custody().provenance(branch, undo_commit)?;
        let reverting = reverting.ok_or(BranchDenial::ReviewUnreadable)?;
        let occurrence = home_product_branch(target.lifecycle_incarnation());
        let undoing =
            observe_branch_revision(self.graph, self.execution, occurrence, reverting.revision)?;
        let draft = [undo_commit.to_le_bytes(), *b"reapply\0"];
        let admitted = self.decide(target, ReferenceMoveKind::Merge, draft.as_flattened())?;
        let patched = WorthQueryPatchedCommit {
            commit: &undoing,
            parent: WorthQueryPatchParent::Single,
        };
        let outcome = patch_branch(
            self.graph,
            self.phase,
            self.scope(),
            &P::merge_policies(),
            target,
            (patched, WorthQueryPatchUse::Revert),
            &admitted,
        )
        .map_err(BranchDenial::Merge)?;
        Ok(match outcome {
            WorthQueryPatchOutcome::Applied { revision, patched } => {
                let revision = ProductRevision(revision);
                self.record_provenance(
                    branch,
                    revision,
                    HomeCommitProvenanceKind::Reapply,
                    undo_commit,
                )?;
                MergeOutcome::Merged {
                    revision,
                    merged: patched,
                }
            }
            WorthQueryPatchOutcome::AlreadyApplied => MergeOutcome::AlreadyCurrent,
            WorthQueryPatchOutcome::Conflicted(preview) => MergeOutcome::Conflicted(preview),
        })
    }

    /// Record what made the commit `branch` reached at `revision`.
    pub(in crate::application_home::branch_catalog) fn record_provenance(
        &self,
        branch: u64,
        revision: ProductRevision,
        kind: HomeCommitProvenanceKind,
        origin: u64,
    ) -> Result<(), BranchDenial> {
        let occurrence = home_product_branch(self.occurrence_of(branch)?);
        let settled =
            observe_branch_revision(self.graph, self.execution, occurrence, revision.get())?;
        let provenance = HomeCommitProvenance {
            branch,
            revision: revision.get(),
            commit: settled.selected_commit().ordinal(),
            kind,
            origin,
        };
        Ok(self
            .custody()
            .record_provenance(self.execution, provenance)?)
    }
}
