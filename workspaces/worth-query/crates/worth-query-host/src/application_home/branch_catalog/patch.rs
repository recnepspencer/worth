//! Picking and reverting one commit.

use worth_proof::ReferenceMoveKind;
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution::facade::application_home_integration::{
    home_product_branch, patch_branch, WorthQuerySettlementCouplingContext,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryDerivedOutput, WorthQueryMergePreview, WorthQueryPatchOutcome, WorthQueryPatchParent,
    WorthQueryPatchUse, WorthQueryPatchedCommit,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;

use super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::decision::{operate, BranchOperation};
use super::recomputation::{remaining_derived, Owed, RecomputedOutput, RecomputedOutputs};
use super::{BranchDenial, ProductRevision, RefSpec};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;
use worth_store_application::HomeCommitProvenanceKind;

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
    /// `revision` is the target's once the outputs the patch moved were derived
    /// again. `commit` is the patch's own commit, as disclosed, absent only
    /// where the target's history could not be read once it settled.
    Applied {
        revision: ProductRevision,
        commit: Option<HistoryRefValue>,
        patched: WorthQueryMergePreview,
        recomputed: RecomputedOutputs,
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

    /// Each output the patch derived again on its target.
    pub fn recomputed_outputs(&self) -> &[RecomputedOutput] {
        match self {
            Self::Applied { recomputed, .. } => recomputed.recomputed(),
            Self::AlreadyApplied | Self::Conflicted(_) => &[],
        }
    }

    fn deriving_again<P: InstallableProgram>(
        mut self,
        branches: &SessionBranches<'_, '_, P>,
        target: WorthQueryProductBranch,
        remaining: Vec<WorthQueryDerivedOutput>,
    ) -> Self {
        if let Self::Applied {
            revision,
            recomputed,
            ..
        } = &mut self
        {
            let already = std::mem::take(recomputed);
            let owed = Owed::Drafted(remaining);
            *recomputed = branches.derive_remaining(target, owed, already);
            *revision = recomputed.settled_revision().unwrap_or(*revision);
        }
        self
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
        let mut remaining = Vec::new();
        operate(self.session, |operation| {
            let label = BranchLabel::Branch(target);
            operation.audited(BranchAuditOperation::CherryPick, label, || {
                let (outcome, owed) = operation.patch(target, expected, commit, (parent, usage))?;
                remaining = owed;
                Ok(outcome)
            })
        })
        .map(|outcome| outcome.deriving_again(self, target, remaining))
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
        let mut remaining = Vec::new();
        operate(self.session, |operation| {
            let label = BranchLabel::Branch(target);
            operation.audited(BranchAuditOperation::RevertCommit, label, || {
                let usage = WorthQueryPatchUse::Revert;
                let (outcome, owed) = operation.patch(target, expected, commit, (parent, usage))?;
                remaining = owed;
                Ok(outcome)
            })
        })
        .map(|outcome| outcome.deriving_again(self, target, remaining))
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn patch(
        &self,
        target: WorthQueryProductBranch,
        expected: ProductRevision,
        commit: &RefSpec,
        (parent, usage): (WorthQueryPatchParent, WorthQueryPatchUse),
    ) -> Result<(PatchOutcome, Vec<WorthQueryDerivedOutput>), BranchDenial> {
        self.admit_whole()?;
        self.refuse_fork_branch(target)?;
        let target = self.observe(target)?;
        self.resume_pending_settlement(&target)?;
        let commit = self.observe_commit(commit)?;
        // Bound to the commit, the parent and the use, so a decision about one
        // change admits no other.
        let draft = [
            commit.selected_commit().ordinal().to_le_bytes(),
            draft_of(parent, usage),
        ];
        // Deciding the move asks the merge ability of the authority the
        // decision is bound to.
        let admitted = self.decide(&target, ReferenceMoveKind::Merge, draft.as_flattened())?;
        if target.reference_generation().get() != expected.get() {
            return Err(BranchDenial::Moved);
        }
        let patched = WorthQueryPatchedCommit {
            commit: &commit,
            parent,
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
            &target,
            (patched, usage),
            &admitted,
            Some(&coupling),
        )
        .map(|settlement| self.after_settlement(settlement))
        .map_err(BranchDenial::Merge)?;
        Ok(match outcome {
            WorthQueryPatchOutcome::AlreadyApplied => (PatchOutcome::AlreadyApplied, Vec::new()),
            WorthQueryPatchOutcome::Conflicted(preview) => {
                (PatchOutcome::Conflicted(self.impacted(preview)), Vec::new())
            }
            WorthQueryPatchOutcome::Applied {
                revision,
                patched,
                recomputed,
            } => {
                let patched = self.impacted(patched);
                let revision = ProductRevision(revision);
                let kind = match usage {
                    WorthQueryPatchUse::Pick { .. } => HomeCommitProvenanceKind::CherryPick,
                    WorthQueryPatchUse::Revert => HomeCommitProvenanceKind::Revert,
                };
                let branch = target.lifecycle_incarnation().ordinal();
                let origin = commit.selected_commit().ordinal();
                self.record_provenance(branch, revision, kind, origin);
                let remaining = remaining_derived(patched.derived_outputs(), &recomputed);
                let recomputed = RecomputedOutputs::from_settled(revision, &recomputed);
                (
                    PatchOutcome::Applied {
                        revision,
                        commit: self.disclose_at(
                            home_product_branch(target.lifecycle_incarnation()),
                            revision,
                        ),
                        patched,
                        recomputed,
                    },
                    remaining,
                )
            }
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
