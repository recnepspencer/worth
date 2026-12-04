//! Reconcile custody from the selected head's indexed merge and patch history.

use worth_query_execution::facade::application_home_integration::{
    home_world_ports, WorthQueryBranchCatalogDenial,
};
use worth_runtime_world::facade::{
    PatchDirection, ProductBranchObservation, RetainedProvenanceKind,
};
use worth_store_application::{HomeCommitProvenance, HomeCommitProvenanceKind as Kind};

use super::super::decision::BranchOperation;
use super::super::BranchDenial;
use crate::program::InstallableProgram;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Reconcile only commits that merged or applied another commit's change.
    pub(in crate::application_home::branch_catalog) fn reconcile_provenance(
        &self,
        target: &ProductBranchObservation,
    ) -> Result<(), BranchDenial> {
        let branch = target.lifecycle_incarnation().ordinal();
        let custody = self.custody();
        let through = custody.reconciled_through(branch)?;
        let head = target.reference_generation().get();
        if head <= through {
            return Ok(());
        }
        let found = home_world_ports(self.graph)
            .branch_port()
            .provenance_since(self.execution, target, through)
            .map_err(WorthQueryBranchCatalogDenial::Ancestry)?;
        // Oldest first: a revert is folded after what it reverts.
        for made in found.iter().rev() {
            let kind = match made.kind {
                RetainedProvenanceKind::Merge => Kind::Merge,
                RetainedProvenanceKind::Patch(PatchDirection::Compensate) => Kind::Revert,
                RetainedProvenanceKind::Patch(
                    PatchDirection::Forward | PatchDirection::Reapply,
                ) => Kind::CherryPick,
            };
            custody.record_provenance(
                self.execution,
                HomeCommitProvenance {
                    branch,
                    revision: made.revision,
                    commit: made.commit.ordinal(),
                    kind,
                    origin: made.origin.ordinal(),
                },
            )?;
        }
        Ok(custody.mark_reconciled(self.execution, branch, head)?)
    }
}
