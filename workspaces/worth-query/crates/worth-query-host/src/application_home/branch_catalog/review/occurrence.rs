//! Where each merge into a branch stands, and applying an undone one again.
//!
//! Reverting a merge undoes it; the merged commits stay in the target's
//! history, so merging the same source again would look already done and
//! silently keep its changes out. The undone state is therefore consulted
//! before a merge, preview, proposal or promotion is taken for already current,
//! and applying it again is an explicit choice that mints new identities.

use worth_proof::ReferenceMoveKind;
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution::facade::application_home_integration::{
    disclose_head, home_product_branch, merge_bases, observe_branch_revision, patch_branch,
    WorthQuerySettlementCouplingContext,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryDerivedOutput, WorthQueryPatchOutcome, WorthQueryPatchParent, WorthQueryPatchUse,
    WorthQueryPatchedCommit,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_runtime_world::facade::{CompositeCommitIdentity, ProductBranchObservation};
use worth_store_application::{HomeCommitProvenance, HomeCommitProvenanceKind};

use super::super::decision::BranchOperation;
use super::super::recomputation::{remaining_derived, RecomputedOutputs};
use super::super::{BranchDenial, MergeOutcome, ProductRevision};
use crate::program::InstallableProgram;
use ancestry::{classify_ancestry, AncestryVerdict};

mod ancestry;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// The undo of a merge into `target` that `source` already holds: its source
    /// is `source`'s head or one of its ancestors. What made the target's
    /// commits is read from its history first, so no lost record hides one.
    pub(in crate::application_home::branch_catalog) fn undone_merge(
        &self,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<Option<u64>, BranchDenial> {
        self.reconcile_provenance(target)?;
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
        let origins: Vec<u64> = undone.iter().map(|(merged, _)| merged.origin).collect();
        Ok(match classify_ancestry(head, &bases, &origins) {
            AncestryVerdict::Proceed => None,
            AncestryVerdict::PreviouslyUndone { merge } => Some(undone[merge].1),
        })
    }

    /// Refuse a merge whose source stands undone on the target.
    pub(in crate::application_home::branch_catalog) fn refuse_undone_merge(
        &self,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<(), BranchDenial> {
        match self.undone_merge(target, source)? {
            Some(reverting) => {
                let branch = target.lifecycle_incarnation().ordinal();
                let undo_commit = self.commit_of(branch, reverting)?;
                Err(BranchDenial::PreviouslyUndoneMerge { undo_commit })
            }
            None => Ok(()),
        }
    }

    /// Apply again the merge `undo_commit` undid on `target`, as a revert of the
    /// undo: one new commit, under new identities.
    pub(in crate::application_home::branch_catalog) fn reapply_undone(
        &self,
        target: &ProductBranchObservation,
        undo_commit: &CompositeCommitIdentity,
    ) -> Result<(MergeOutcome, Vec<WorthQueryDerivedOutput>), BranchDenial> {
        self.reconcile_provenance(target)?;
        let branch = target.lifecycle_incarnation().ordinal();
        let reverting = undo_commit.ordinal();
        let undone = self.custody().undone_merges(branch)?;
        if !undone.iter().any(|(_, undoing)| *undoing == reverting) {
            return Err(BranchDenial::NothingUndone);
        }
        let undoing = self.custody().provenance(branch, reverting)?;
        let undoing = undoing.ok_or(BranchDenial::ReviewUnreadable)?;
        let occurrence = home_product_branch(target.lifecycle_incarnation());
        let undoing =
            observe_branch_revision(self.graph, self.execution, occurrence, undoing.revision)?;
        let draft = [reverting.to_le_bytes(), *b"reapply\0"];
        let admitted = self.decide(target, ReferenceMoveKind::Merge, draft.as_flattened())?;
        let patched = WorthQueryPatchedCommit {
            commit: &undoing,
            parent: WorthQueryPatchParent::Single,
        };
        let principal = self.session.call_principal();
        let families = self.coupled_families();
        let coupling = WorthQuerySettlementCouplingContext {
            principal: &principal,
            families: &families,
        };
        let outcome = patch_branch(
            self.graph,
            self.phase,
            self.scope(),
            &P::merge_policies(),
            target,
            (patched, WorthQueryPatchUse::Revert),
            &admitted,
            Some(&coupling),
        )
        .map(|settlement| self.after_settlement(settlement))
        .map_err(BranchDenial::Merge)?;
        Ok(match outcome {
            WorthQueryPatchOutcome::Applied {
                revision,
                patched,
                recomputed,
            } => {
                let revision = ProductRevision(revision);
                let kind = HomeCommitProvenanceKind::Reapply;
                self.record_provenance(branch, revision, kind, reverting);
                let merged = self.impacted(patched);
                let remaining = remaining_derived(merged.derived_outputs(), &recomputed);
                let recomputed = RecomputedOutputs::from_settled(revision, &recomputed);
                (
                    MergeOutcome::Merged {
                        revision,
                        commit: self.disclose_at(
                            home_product_branch(target.lifecycle_incarnation()),
                            revision,
                        ),
                        merged,
                        recomputed,
                    },
                    remaining,
                )
            }
            WorthQueryPatchOutcome::AlreadyApplied => (MergeOutcome::AlreadyCurrent, Vec::new()),
            WorthQueryPatchOutcome::Conflicted(preview) => {
                (MergeOutcome::Conflicted(self.impacted(preview)), Vec::new())
            }
        })
    }

    /// Record what made the commit `branch` reached at `revision`. The move has
    /// settled whatever this write does: a record it fails to write is read
    /// back from history before the branch's merges are next classified.
    pub(in crate::application_home::branch_catalog) fn record_provenance(
        &self,
        branch: u64,
        revision: ProductRevision,
        kind: HomeCommitProvenanceKind,
        origin: u64,
    ) {
        let recorded = self.commit_at(branch, revision).and_then(|commit| {
            let provenance = HomeCommitProvenance {
                branch,
                revision: revision.get(),
                commit: commit.ordinal(),
                kind,
                origin,
            };
            Ok(self
                .custody()
                .record_provenance(self.execution, provenance)?)
        });
        drop(recorded);
    }

    /// The commit `branch` reached at `revision`.
    pub(in crate::application_home::branch_catalog) fn commit_at(
        &self,
        branch: u64,
        revision: ProductRevision,
    ) -> Result<CompositeCommitIdentity, BranchDenial> {
        let occurrence = home_product_branch(self.occurrence_of(branch)?);
        let settled =
            observe_branch_revision(self.graph, self.execution, occurrence, revision.get())?;
        Ok(*settled.selected_commit())
    }

    /// The commit `branch` reached at `revision`, as disclosed. A settlement has
    /// moved the branch whatever this read does, so one that cannot read the
    /// branch's history answers nothing rather than refusing the move.
    pub(in crate::application_home::branch_catalog) fn disclose_at(
        &self,
        branch: WorthQueryProductBranch,
        revision: ProductRevision,
    ) -> Option<HistoryRefValue> {
        let settled =
            observe_branch_revision(self.graph, self.execution, branch, revision.get()).ok()?;
        disclose_head(self.graph, self.execution, &settled).ok()
    }

    /// The commit of `branch` recorded under `ordinal`, by the revision custody
    /// recorded it at.
    pub(in crate::application_home::branch_catalog) fn commit_of(
        &self,
        branch: u64,
        ordinal: u64,
    ) -> Result<CompositeCommitIdentity, BranchDenial> {
        let made = self.custody().provenance(branch, ordinal)?;
        let made = made.ok_or(BranchDenial::ReviewUnreadable)?;
        self.commit_at(branch, ProductRevision(made.revision))
    }
}
