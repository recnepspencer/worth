//! Diffing two references, and merging one branch into another.

use crate::application_home::HomeCommitProvenanceKind;
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution::facade::branch_merge::{
    WorthQueryDisclosureScope, WorthQueryMergeOutcome, WorthQueryMergePreview,
    WorthQueryMergeResolutions, WorthQueryMergeReview, WorthQueryPreviewOutcome,
    WorthQuerySemanticChange, WorthQuerySemanticDiff,
};
use worth_query_execution::facade::{
    application_home_integration::{
        diff_commits, merge_bases, merge_branch, preview_branch_merge,
        WorthQueryAdmittedDisclosure, WorthQueryMergePreviewDetail,
        WorthQuerySettlementCouplingContext,
    },
    product::WorthQueryProductBranch,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::decision::{operate, BranchOperation};
use super::recomputation::{RecomputedOutput, RecomputedOutputs};
use super::{BranchAbility, BranchDenial, CommitId, ProductRevision, RefSpec};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

/// What merging one branch into another did.
#[derive(Debug)]
pub enum MergeOutcome {
    /// The target already holds everything the source does. Nothing moved.
    AlreadyCurrent,
    /// The merge cannot be decided. Nothing moved.
    Conflicted(WorthQueryMergePreview),
    /// `revision` is the target's once the outputs the merge moved were derived
    /// again: the revision a next move of it expects. `commit` is the merge
    /// commit itself, as disclosed, with the recomputed outputs. It is absent only where
    /// the target's history could not be read once the merge had settled.
    Merged {
        revision: ProductRevision,
        commit: Option<HistoryRefValue>,
        merged: WorthQueryMergePreview,
        recomputed: RecomputedOutputs,
    },
}

impl MergeOutcome {
    /// Each output the merge derived again on its target.
    pub fn recomputed_outputs(&self) -> &[RecomputedOutput] {
        match self {
            Self::Merged { recomputed, .. } => recomputed.recomputed(),
            Self::AlreadyCurrent | Self::Conflicted(_) => &[],
        }
    }
}

/// A diff and a preview of the whole product need the ability to read branches, and
/// a merge the ability to merge as well, or, where the program declares a reach,
/// reach over every record the source touched. What a scope names needs only that
/// scope's, less the records a principal that may not read branches does not reach.
impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// The net changes from `from` to `to`. Reads the records the commits
    /// between them touched, and no others.
    pub fn diff(
        &self,
        from: &RefSpec,
        to: &RefSpec,
    ) -> Result<WorthQuerySemanticDiff, BranchDenial> {
        operate(self.session, |operation| {
            let disclosed = operation.admit_reading()?;
            let heads = operation.observe_refs(from, to)?;
            operation.diff(&disclosed, &heads)
        })
    }

    /// The net changes `scope` names. What lies outside it changes nothing of the
    /// answer.
    pub fn diff_within(
        &self,
        scope: &WorthQueryDisclosureScope<P::Schema>,
        from: &RefSpec,
        to: &RefSpec,
    ) -> Result<WorthQuerySemanticDiff, BranchDenial> {
        operate(self.session, |operation| {
            let disclosed = operation.admit_scope(scope)?;
            let heads = (operation.observe_named(from)?, operation.observe_named(to)?);
            let disclosed = operation.within_reach(disclosed, (&heads.0, &heads.1))?;
            operation.diff(&disclosed, &heads)
        })
    }

    /// What merging `from` into `into` would do. Nothing moves.
    pub fn preview_merge(
        &self,
        into: WorthQueryProductBranch,
        from: WorthQueryProductBranch,
    ) -> Result<WorthQueryPreviewOutcome, BranchDenial> {
        operate(self.session, |operation| {
            let disclosed = operation.admit_reading()?;
            let heads = operation.heads(into, from)?;
            // A reverted merge leaves the source in the target's history: the
            // preview would call it current and hide the undo.
            operation.refuse_undone_merge(&heads.0, &heads.1)?;
            operation.preview(&disclosed, &heads)
        })
    }

    /// [`Self::preview_merge`], with what the target itself changed since the
    /// comparison base in [`WorthQueryMergePreview::target_changes`], read in
    /// the same admitted operation. The preview carries no target diff where a
    /// disputed comparison base prevents an exact answer.
    pub fn preview_merge_with_target_changes(
        &self,
        into: WorthQueryProductBranch,
        from: WorthQueryProductBranch,
    ) -> Result<WorthQueryPreviewOutcome, BranchDenial> {
        operate(self.session, |operation| {
            let disclosed = operation.admit_reading()?;
            let heads = operation.heads(into, from)?;
            operation.refuse_undone_merge(&heads.0, &heads.1)?;
            match operation.preview_detail(
                &disclosed,
                &heads,
                WorthQueryMergePreviewDetail::WithTargetChanges,
            )? {
                WorthQueryPreviewOutcome::Preview(preview) => operation
                    .attach_target_changes(preview, &disclosed, heads.0)
                    .map(WorthQueryPreviewOutcome::Preview),
                current => Ok(current),
            }
        })
    }

    /// Every maximal common ancestor of two references. More than one is a
    /// criss-cross. Reads the history since them, and no record.
    pub fn merge_bases(
        &self,
        one: &RefSpec,
        other: &RefSpec,
    ) -> Result<Vec<CommitId>, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let (one, other) = operation.observe_refs(one, other)?;
            Ok(merge_bases(
                operation.graph,
                operation.execution,
                &one,
                &other,
            )?)
        })
    }

    /// What merging `from` into `into` would do to what `scope` names, as if the
    /// rest did not exist. The program's rules are judged over all of a product, so
    /// this says nothing of them, and settling a merge needs the whole.
    pub fn preview_merge_within(
        &self,
        scope: &WorthQueryDisclosureScope<P::Schema>,
        into: &RefSpec,
        from: &RefSpec,
    ) -> Result<WorthQueryPreviewOutcome, BranchDenial> {
        operate(self.session, |operation| {
            let disclosed = operation.admit_scope(scope)?;
            let heads = (
                operation.observe_named(into)?,
                operation.observe_named(from)?,
            );
            let disclosed = operation.within_reach(disclosed, (&heads.0, &heads.1))?;
            operation.preview(&disclosed, &heads)
        })
    }

    /// Merge `from` into `into` as a preview of it was reviewed: those two branches,
    /// that way around, while each is at the head the preview was of. The merge is
    /// one commit, whose first parent is the target's head and whose second is the
    /// source's, and it is published only if it has no conflict.
    pub fn merge(
        &self,
        into: WorthQueryProductBranch,
        from: WorthQueryProductBranch,
        review: &WorthQueryMergeReview,
    ) -> Result<MergeOutcome, BranchDenial> {
        operate(self.session, |operation| {
            let label = BranchLabel::Branch(into);
            operation.audited(BranchAuditOperation::Merge, label, || {
                operation.merge_reviewed(into, from, review)
            })
        })
    }

    /// Apply again, under new identities, the merge into `into` that the revert
    /// `undo_commit` undid, while `into` is at `expected`. A source whose merge
    /// stands undone merges in no other way: its commits are already in the
    /// target's history. `PreviouslyUndoneMerge` names the undo to pass.
    pub fn reapply_undone_merge(
        &self,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
        undo_commit: &CommitId,
    ) -> Result<MergeOutcome, BranchDenial> {
        operate(self.session, |operation| {
            let label = BranchLabel::Branch(into);
            operation.audited(BranchAuditOperation::Merge, label, || {
                operation.admit_whole()?;
                operation.refuse_fork_branch(into)?;
                let _turn = operation.session.home.environments().lifecycle();
                operation.recover_pending_on(into.occurrence_ordinal())?;
                let target = operation.observe(into)?;
                operation.admit_merge_target(&target)?;
                if target.reference_generation().get() != expected.get() {
                    return Err(BranchDenial::Moved);
                }
                operation.reapply_undone(&target, undo_commit)
            })
        })
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn merge_reviewed(
        &self,
        into: WorthQueryProductBranch,
        from: WorthQueryProductBranch,
        review: &WorthQueryMergeReview,
    ) -> Result<MergeOutcome, BranchDenial> {
        self.admit_merge_authority()?;
        review.check_branches(into, from)?;
        // One movement of a target at a time: an approval or promotion that
        // began on it and did not learn its fate is settled first.
        let _turn = self.session.home.environments().lifecycle();
        self.recover_pending_on(into.occurrence_ordinal())?;
        let (target, source) = self.heads(into, from)?;
        self.admit_merge_protection(&target, &source)?;
        // Before the target is taken to hold the source already: a reverted
        // merge leaves the source in its history.
        self.refuse_undone_merge(&target, &source)?;
        let authority = self.merge_authority(&target, &source)?;
        // Deciding the move asks the merge ability, or the reach, of the
        // authority the decision is bound to.
        let draft = source.selected_commit().ordinal().to_le_bytes();
        let admitted = self.decide_merge(&target, &draft, &authority)?;
        let mismatch = review.check_heads(self.graph, self.execution, (&target, &source));
        if let Some(moved) = mismatch.map_err(BranchDenial::Merge)? {
            return Err(moved.into());
        }
        let resolutions = WorthQueryMergeResolutions::default();
        let principal = self.session.call_principal();
        let families = self.coupled_families();
        let coupling = WorthQuerySettlementCouplingContext {
            principal: &principal,
            families: &families,
        };
        let merged = merge_branch(
            self.graph,
            self.phase,
            self.scope(),
            &P::merge_policies(),
            (&target, &source, &resolutions),
            &admitted,
            Some(&coupling),
        )
        .map(|settlement| self.after_settlement(settlement))
        .map_err(BranchDenial::Merge)?;
        Ok(match merged {
            WorthQueryMergeOutcome::AlreadyCurrent => MergeOutcome::AlreadyCurrent,
            WorthQueryMergeOutcome::Conflicted(preview) => {
                MergeOutcome::Conflicted(self.impacted(preview))
            }
            WorthQueryMergeOutcome::Merged {
                revision,
                merged,
                recomputed,
            } => {
                let merged = self.impacted(merged);
                let revision = ProductRevision(revision);
                let branch = target.lifecycle_incarnation().ordinal();
                let origin = source.selected_commit().ordinal();
                self.settled_branch_write(BranchAuditOperation::Merge.code(), into, revision);
                self.record_provenance(branch, revision, HomeCommitProvenanceKind::Merge, origin);
                let recomputed = RecomputedOutputs::from_settled(revision, &recomputed);
                MergeOutcome::Merged {
                    revision,
                    commit: self.disclose_at(into, revision),
                    merged,
                    recomputed,
                }
            }
        })
    }

    /// The two heads of a merge.
    fn heads(
        &self,
        into: WorthQueryProductBranch,
        from: WorthQueryProductBranch,
    ) -> Result<(ProductBranchObservation, ProductBranchObservation), BranchDenial> {
        self.refuse_fork_branch(into)?;
        self.refuse_fork_branch(from)?;
        Ok((self.observe(into)?, self.observe(from)?))
    }

    fn diff(
        &self,
        disclosed: &WorthQueryAdmittedDisclosure,
        (from, to): &(ProductBranchObservation, ProductBranchObservation),
    ) -> Result<WorthQuerySemanticDiff, BranchDenial> {
        diff_commits(self.graph, self.execution, disclosed, from, to).map_err(BranchDenial::Merge)
    }

    pub(super) fn preview(
        &self,
        disclosed: &WorthQueryAdmittedDisclosure,
        heads: &(ProductBranchObservation, ProductBranchObservation),
    ) -> Result<WorthQueryPreviewOutcome, BranchDenial> {
        self.preview_detail(disclosed, heads, WorthQueryMergePreviewDetail::Settlement)
    }

    fn preview_detail(
        &self,
        disclosed: &WorthQueryAdmittedDisclosure,
        (target, source): &(ProductBranchObservation, ProductBranchObservation),
        detail: WorthQueryMergePreviewDetail,
    ) -> Result<WorthQueryPreviewOutcome, BranchDenial> {
        let outcome = preview_branch_merge(
            self.graph,
            self.phase,
            &P::merge_policies(),
            disclosed,
            (target, source),
            detail,
        )
        .map_err(BranchDenial::Merge)?;
        Ok(self.impacted_outcome(outcome))
    }

    fn attach_target_changes(
        &self,
        preview: WorthQueryMergePreview,
        disclosed: &WorthQueryAdmittedDisclosure,
        target: ProductBranchObservation,
    ) -> Result<WorthQueryMergePreview, BranchDenial> {
        let Some((first, rest)) = preview.bases().split_first() else {
            return Ok(preview);
        };
        let since = |base| {
            let base = self.observe_beside(&target, base)?;
            self.diff(disclosed, &(base, target.clone()))
                .map(WorthQuerySemanticDiff::into_changes)
        };
        if rest.is_empty() {
            let changes = since(first)?;
            return Ok(preview.with_target_changes(Some(changes)));
        }
        let Some(records) = preview.target_changes() else {
            return Ok(preview);
        };
        // Naming and workflows retain their own historical semantics.
        let domain_changes = |diff: Vec<WorthQuerySemanticChange>| {
            diff.into_iter()
                .filter(|change| {
                    matches!(
                        change,
                        WorthQuerySemanticChange::Naming { .. }
                            | WorthQuerySemanticChange::Workflow { .. },
                    )
                })
                .collect::<Vec<_>>()
        };
        let domains = domain_changes(since(first)?);
        for base in rest {
            if domain_changes(since(base)?) != domains {
                return Ok(preview.with_target_changes(None));
            }
        }
        let changes = records.iter().cloned().chain(domains).collect();
        Ok(preview.with_target_changes(Some(changes)))
    }
}
