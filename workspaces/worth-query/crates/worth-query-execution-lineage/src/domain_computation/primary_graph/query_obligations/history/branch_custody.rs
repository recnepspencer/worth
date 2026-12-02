//! Live inspection of the folded journal, with its one publication driver.
use super::*;
use worth_foundational::facade::DurableProductBranchIncarnation;
use worth_runtime_world::facade::ProductBranchObservation;

impl QueryObligationHistory {
    /// Whether work scoped to `branch` is still open. Like
    /// `managed_run_obligations`, a record staged for the Home's next WAL
    /// member is effective once its receipt proves it committed. An unproven
    /// acquisition holds the branch open. Observer calls issue no publication.
    pub fn branch_obligations_open(
        &self,
        branch: &ProductBranchObservation,
        run_released: impl Fn(&journal::QueryManagedRunObligation) -> bool,
    ) -> bool {
        let occurrence = branch.lifecycle_incarnation();
        let Some(owner) = occurrence.owner_identity().durable() else {
            return self
                .state()
                .local_operations
                .contains_key(&occurrence.ordinal());
        };
        let occurrence =
            DurableProductBranchIncarnation::from_recorded(owner, occurrence.ordinal());
        let medium = self.medium.get();
        let state = self.state();
        let Some(journal) = state.journal.as_ref() else {
            return false;
        };
        journal.ledger.has_open_branch_obligations(
            occurrence,
            journal.pending.as_ref(),
            &journal.staged,
            |frame| medium.is_some_and(|medium| medium.staged_publication_committed(frame)),
            run_released,
        )
    }
}

impl super::journal_publication::QueryObligationPublication<'_> {
    /// End acquisitions for this occurrence while the publication driver is held.
    pub fn retire_branch(&self, occurrence: u64) {
        self.history().record_branch_retirement(occurrence);
    }
}
