//! What made each commit of a branch, read from its history.
//!
//! World records each commit's parents and the patch it used, so whether a
//! commit merged, picked or reverted, and of what, is history's to tell. The
//! custody records it as each settles; a record lost to a crash or an
//! unresolved write is read back here, before a branch's merges are classified,
//! so a lost record never hides an undone merge. History is read back to
//! where it was read before; a branch whose unread history is longer than the
//! lookup bound cannot be classified, and its merges refuse with
//! `HistoryUnavailable` rather than answer without it.

use worth_query_execution::facade::application_home_integration::{
    home_product_branch, walk_branch_history,
};
use worth_runtime_world::facade::{PatchDirection, ProductBranchObservation};
use worth_store_application::{HomeCommitProvenance, HomeCommitProvenanceKind as Kind};

use super::super::decision::BranchOperation;
use super::super::BranchDenial;
use crate::program::InstallableProgram;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Record what made every commit of `target`'s branch since its history
    /// was last read. Work is the commits since then.
    pub(in crate::application_home::branch_catalog) fn reconcile_provenance(
        &self,
        target: &ProductBranchObservation,
    ) -> Result<(), BranchDenial> {
        let occurrence = target.lifecycle_incarnation();
        let branch = occurrence.ordinal();
        let custody = self.custody();
        let through = custody.reconciled_through(branch)?;
        let head = target.reference_generation().get();
        if head <= through {
            return Ok(());
        }
        let mut found = Vec::new();
        let walked = walk_branch_history(
            self.graph,
            self.execution,
            home_product_branch(occurrence),
            |observed| {
                let revision = observed.reference_generation().get();
                if observed.lifecycle_incarnation() != occurrence || revision <= through {
                    return Ok(false);
                }
                found.extend(made_by(branch, observed));
                Ok(true)
            },
        );
        // A walk that did not reach what was read before records nothing and
        // moves nothing: a revert folded before the merge it undid would be
        // lost, and a mark past a gap would hide whatever the gap holds.
        walked?;
        // Oldest first: a revert is folded after what it reverts.
        for made in found.into_iter().rev() {
            custody.record_provenance(self.execution, made)?;
        }
        Ok(custody.mark_reconciled(self.execution, branch, head)?)
    }
}

/// What made `observed`'s commit, by its parents and the patch it used. A
/// commit authored directly made nothing to record.
fn made_by(branch: u64, observed: &ProductBranchObservation) -> Option<HomeCommitProvenance> {
    let (kind, origin) = match (observed.merged_source(), observed.patched()) {
        (Some(source), _) => (Kind::Merge, source.ordinal()),
        (None, Some((patched, PatchDirection::Compensate))) => (Kind::Revert, patched.ordinal()),
        (None, Some((patched, PatchDirection::Forward | PatchDirection::Reapply))) => {
            (Kind::CherryPick, patched.ordinal())
        }
        (None, None) => return None,
    };
    Some(HomeCommitProvenance {
        branch,
        revision: observed.reference_generation().get(),
        commit: observed.selected_commit().ordinal(),
        kind,
        origin,
    })
}
