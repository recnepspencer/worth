//! Picking and reverting one commit.

use worth_proof::ReferenceMoveKind;
use worth_query_execution::facade::application_home_integration::patch_branch;
use worth_query_execution::facade::branch_merge::{
    WorthQueryMergePreview, WorthQueryPatchOutcome, WorthQueryPatchParent, WorthQueryPatchUse,
    WorthQueryPatchedCommit,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;

use super::decision::operate;
use super::{BranchDenial, ProductRevision, RefSpec};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

/// How a pick is made.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CherryPickOptions {
    redundant: bool,
}

impl CherryPickOptions {
    /// Apply the change once more where the target already holds it. It is then a
    /// change of its own, and counts again.
    pub const fn allow_redundant_pick(self) -> Self {
        Self { redundant: true }
    }
}

/// What picking or reverting a commit did.
#[derive(Debug)]
pub enum PatchOutcome {
    /// The target holds the change already, or it changed nothing. Nothing moved.
    AlreadyApplied,
    /// The target's own changes cannot be reconciled with it. Nothing moved.
    Conflicted(WorthQueryMergePreview),
    Applied {
        revision: ProductRevision,
        patched: WorthQueryMergePreview,
    },
}

impl PatchOutcome {
    /// The revision the target reached, where it moved.
    pub const fn settled_revision(&self) -> Option<ProductRevision> {
        match self {
            Self::Applied { revision, .. } => Some(*revision),
            Self::AlreadyApplied | Self::Conflicted(_) => None,
        }
    }
}

/// A pick and a revert write the whole product, and disclose what they change of
/// it, so each needs the abilities that grant the whole product.
impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Make on `target` what `commit` changed against one parent, while `target`
    /// is at `expected`. The change keeps its events' identities, so merging the
    /// branch it came from later counts them once.
    pub fn cherry_pick(
        &self,
        target: WorthQueryProductBranch,
        expected: ProductRevision,
        commit: &RefSpec,
        parent: WorthQueryPatchParent,
        options: CherryPickOptions,
    ) -> Result<PatchOutcome, BranchDenial> {
        let usage = WorthQueryPatchUse::Pick {
            redundant: options.redundant,
        };
        self.patch(target, expected, commit, (parent, usage))
    }

    /// Undo on `target` what `commit` changed against one parent, while `target`
    /// is at `expected`. Nothing already recorded changes: the opposite is a new
    /// commit, under new identities, and can itself be reverted.
    pub fn revert_commit(
        &self,
        target: WorthQueryProductBranch,
        expected: ProductRevision,
        commit: &RefSpec,
        parent: WorthQueryPatchParent,
    ) -> Result<PatchOutcome, BranchDenial> {
        self.patch(
            target,
            expected,
            commit,
            (parent, WorthQueryPatchUse::Revert),
        )
    }

    fn patch(
        &self,
        target: WorthQueryProductBranch,
        expected: ProductRevision,
        commit: &RefSpec,
        (parent, usage): (WorthQueryPatchParent, WorthQueryPatchUse),
    ) -> Result<PatchOutcome, BranchDenial> {
        operate(self.session, |operation| {
            operation.admit_whole()?;
            operation.refuse_fork_branch(target)?;
            let target = operation.observe(target)?;
            let commit = operation.observe_commit(commit)?;
            // Bound to the commit, the parent and the use, so a decision about one
            // change admits no other.
            let draft = [
                commit.selected_commit().ordinal().to_le_bytes(),
                draft_of(parent, usage),
            ];
            // Deciding the move asks the merge ability of the authority the
            // decision is bound to.
            let admitted =
                operation.decide(&target, ReferenceMoveKind::Merge, draft.as_flattened())?;
            if target.reference_generation().get() != expected.get() {
                return Err(BranchDenial::Moved);
            }
            let patched = WorthQueryPatchedCommit {
                commit: &commit,
                parent,
            };
            let outcome = patch_branch(
                operation.graph,
                operation.phase,
                operation.scope(),
                &P::merge_policies(),
                &target,
                (patched, usage),
                &admitted,
            )
            .map_err(BranchDenial::Merge)?;
            Ok(match outcome {
                WorthQueryPatchOutcome::AlreadyApplied => PatchOutcome::AlreadyApplied,
                WorthQueryPatchOutcome::Conflicted(preview) => PatchOutcome::Conflicted(preview),
                WorthQueryPatchOutcome::Applied { revision, patched } => PatchOutcome::Applied {
                    revision: ProductRevision(revision),
                    patched,
                },
            })
        })
    }
}

fn draft_of(parent: WorthQueryPatchParent, usage: WorthQueryPatchUse) -> [u8; 8] {
    let [named, index] = match parent {
        WorthQueryPatchParent::Single => [0, 0],
        WorthQueryPatchParent::Mainline(index) => [1, index],
    };
    let usage = match usage {
        WorthQueryPatchUse::Pick { redundant: false } => 0,
        WorthQueryPatchUse::Pick { redundant: true } => 1,
        WorthQueryPatchUse::Revert => 2,
    };
    [named, index, usage, 0, 0, 0, 0, 0]
}
