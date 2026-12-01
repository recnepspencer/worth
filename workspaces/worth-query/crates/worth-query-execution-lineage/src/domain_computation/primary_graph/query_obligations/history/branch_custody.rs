//! Live inspection of the folded journal, with its one publication driver.
use super::*;
use worth_foundational::facade::DurableProductBranchIncarnation;
use worth_runtime_world::facade::ProductBranchObservation;

impl QueryObligationHistory {
    pub fn branch_obligations_open(
        &self,
        branch: &ProductBranchObservation,
        run_released: impl Fn(&journal::QueryManagedRunObligation) -> bool,
    ) -> bool {
        let occurrence = branch.lifecycle_incarnation();
        let Some(owner) = occurrence.owner_identity().durable() else {
            return false;
        };
        let occurrence =
            DurableProductBranchIncarnation::from_recorded(owner, occurrence.ordinal());
        let name = branch.branch_identity().name().as_str();
        self.state().journal.as_ref().is_some_and(|journal| {
            journal.ledger.has_open_branch_obligations(
                occurrence,
                name,
                journal.pending.as_ref(),
                run_released,
            )
        })
    }
}

impl super::journal_publication::QueryObligationPublication<'_> {
    /// End acquisitions for this occurrence while the publication driver is held.
    pub fn retire_branch(&self, occurrence: u64) {
        self.history().record_branch_retirement(occurrence);
    }
}
