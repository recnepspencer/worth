//! Diffing two references, and merging one branch into another.

use worth_proof::ReferenceMoveKind;
use worth_query_execution::facade::branch_merge::{
    WorthQueryDisclosureScope, WorthQueryMergeOutcome, WorthQueryMergePreview,
    WorthQueryPreviewOutcome, WorthQuerySemanticDiff,
};
use worth_query_execution::facade::{
    application_home_integration::{
        diff_commits, merge_branch, preview_branch_merge, WorthQueryAdmittedDisclosure,
    },
    product::WorthQueryProductBranch,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::decision::{operate, BranchOperation};
use super::{BranchDenial, ProductRevision, RefSpec};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

/// What merging one branch into another did.
#[derive(Debug)]
pub enum MergeOutcome {
    /// The target already holds everything the source does. Nothing moved.
    AlreadyCurrent,
    /// The merge cannot be decided. Nothing moved.
    Conflicted(WorthQueryMergePreview),
    Merged {
        revision: ProductRevision,
        merged: WorthQueryMergePreview,
    },
}

/// A diff and a preview of the whole product need the ability to read branches, and
/// a merge the ability to merge as well. What a scope names needs only that scope's.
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
            operation.preview(&disclosed, &operation.heads(into, from)?)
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
            operation.preview(&disclosed, &heads)
        })
    }

    /// Merge `from` into `into`, while `into` is at `expected` and `from` at
    /// `reviewed`, so a merge brings no commit its caller has not seen. The merge is
    /// one commit, whose first parent is the target's head and whose second is the
    /// source's, and it is published only if it has no conflict.
    pub fn merge(
        &self,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
        from: WorthQueryProductBranch,
        reviewed: ProductRevision,
    ) -> Result<MergeOutcome, BranchDenial> {
        operate(self.session, |operation| {
            operation.admit_whole()?;
            let (target, source) = operation.heads(into, from)?;
            // Deciding the move asks the merge ability of the authority the
            // decision is bound to.
            let draft = source.selected_commit().ordinal().to_le_bytes();
            let admitted = operation.decide(&target, ReferenceMoveKind::Merge, &draft)?;
            if target.reference_generation().get() != expected.get() {
                return Err(BranchDenial::Moved);
            }
            if source.reference_generation().get() != reviewed.get() {
                return Err(BranchDenial::SourceMoved);
            }
            let merged = merge_branch(
                operation.graph,
                operation.phase,
                operation.scope(),
                &P::merge_policies(),
                (&target, &source),
                &admitted,
            )
            .map_err(BranchDenial::Merge)?;
            Ok(match merged {
                WorthQueryMergeOutcome::AlreadyCurrent => MergeOutcome::AlreadyCurrent,
                WorthQueryMergeOutcome::Conflicted(preview) => MergeOutcome::Conflicted(preview),
                WorthQueryMergeOutcome::Merged { revision, merged } => MergeOutcome::Merged {
                    revision: ProductRevision(revision),
                    merged,
                },
            })
        })
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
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

    fn preview(
        &self,
        disclosed: &WorthQueryAdmittedDisclosure,
        (target, source): &(ProductBranchObservation, ProductBranchObservation),
    ) -> Result<WorthQueryPreviewOutcome, BranchDenial> {
        preview_branch_merge(
            self.graph,
            self.phase,
            &P::merge_policies(),
            disclosed,
            (target, source),
        )
        .map_err(BranchDenial::Merge)
    }
}
