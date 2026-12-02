//! Live inspection of the folded journal, with its one publication driver.
use super::*;
use worth_foundational::facade::DurableProductBranchIncarnation;
use worth_runtime_world::facade::ProductBranchObservation;

impl QueryObligationHistory {
    /// Whether work scoped to `branch` is still open. Like
    /// `managed_run_obligations`, records staged for the Home's next WAL
    /// member are published first and fold on only once their real receipt
    /// proves them committed; a staged frame of unproven fate counts like the
    /// pending frame, so its acquisition holds the branch open. It takes no
    /// publication driver, so a caller holding one may observe.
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
        let staged = self
            .state()
            .journal
            .as_ref()
            .is_some_and(|journal| !journal.staged.is_empty());
        let medium = self.medium.get();
        if staged && let Some(medium) = medium {
            medium.publish_staged();
        }
        let state = self.state();
        let Some(journal) = state.journal.as_ref() else {
            return false;
        };
        let durable = journal.durable_ledger(|frame| {
            medium.is_some_and(|medium| medium.staged_publication_committed(frame))
        });
        let unproven = journal
            .staged
            .iter()
            .filter(|frame| frame.position() > durable.position());
        std::iter::once(journal.pending.as_ref())
            .chain(unproven.map(Some))
            .any(|frame| durable.has_open_branch_obligations(occurrence, frame, &run_released))
    }
}

impl super::journal_publication::QueryObligationPublication<'_> {
    /// End acquisitions for this occurrence while the publication driver is held.
    pub fn retire_branch(&self, occurrence: u64) {
        self.history().record_branch_retirement(occurrence);
    }
}
