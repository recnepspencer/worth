//! Diffing two references, and merging one branch into another.

use worth_proof::ReferenceMoveKind;
use worth_query_execution::facade::branch_merge::{
    WorthQueryMergeOutcome, WorthQueryMergePreview, WorthQueryPreviewOutcome,
    WorthQuerySemanticDiff,
};
use worth_query_execution::facade::{
    application_home_integration::{diff_commits, merge_branch, preview_branch_merge},
    product::WorthQueryProductBranch,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::decision::{operate, BranchOperation};
use super::{BranchAbility, BranchDenial, ProductRevision, RefSpec};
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

/// A diff and a merge disclose and write the whole product, so each needs the
/// abilities that grant the whole product.
impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// The net changes from `from` to `to`. Reads the records the commits
    /// between them touched, and no others.
    pub fn diff(
        &self,
        from: &RefSpec,
        to: &RefSpec,
    ) -> Result<WorthQuerySemanticDiff, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            operation.require(BranchAbility::Merge)?;
            let (from, to) = (operation.observe_ref(from)?, operation.observe_ref(to)?);
            diff_commits(operation.graph, operation.execution, &from, &to)
                .map_err(BranchDenial::Merge)
        })
    }

    /// What merging `from` into `into` would do. Nothing moves.
    pub fn preview_merge(
        &self,
        into: WorthQueryProductBranch,
        from: WorthQueryProductBranch,
    ) -> Result<WorthQueryPreviewOutcome, BranchDenial> {
        operate(self.session, |operation| {
            let (target, source) = operation.disclosed(into, from)?;
            operation.require(BranchAbility::Merge)?;
            preview_branch_merge(
                operation.graph,
                operation.phase,
                &P::merge_policies(),
                &target,
                &source,
            )
            .map_err(BranchDenial::Merge)
        })
    }

    /// Merge `from` into `into`, while `into` is at `expected`. The merge is
    /// one commit, whose first parent is the target's head and whose second is
    /// the source's, and it is published only if it has no conflict.
    pub fn merge(
        &self,
        into: WorthQueryProductBranch,
        expected: ProductRevision,
        from: WorthQueryProductBranch,
    ) -> Result<MergeOutcome, BranchDenial> {
        operate(self.session, |operation| {
            let (target, source) = operation.disclosed(into, from)?;
            // Deciding the move asks the merge ability of the authority the
            // decision is bound to.
            let draft = source.selected_commit().ordinal().to_le_bytes();
            let admitted = operation.decide(&target, ReferenceMoveKind::Merge, &draft)?;
            if target.reference_generation().get() != expected.get() {
                return Err(BranchDenial::Moved);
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
    /// The two heads, to a principal a merge of them may be disclosed to.
    fn disclosed(
        &self,
        into: WorthQueryProductBranch,
        from: WorthQueryProductBranch,
    ) -> Result<(ProductBranchObservation, ProductBranchObservation), BranchDenial> {
        self.require(BranchAbility::ReadBranches)?;
        self.refuse_fork_branch(into)?;
        self.refuse_fork_branch(from)?;
        Ok((self.observe(into)?, self.observe(from)?))
    }
}
