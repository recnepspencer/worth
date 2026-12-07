//! The serving runtime's ordered journals: borrowed by name, with the
//! per-journal unresolved state that outlives each borrow until reopen.

use std::sync::MutexGuard;

use super::ServingPhysicalRuntime;
use crate::physical_runtime::ordered_journal::OrderedJournalState;
use crate::physical_runtime::{OrderedJournal, OrderedJournalDenial, OrderedJournalGrowth};
use worth_store_ordered_journal::facade::OrderedJournalName;

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime) fn ordered_journal_owner(
        &self,
    ) -> std::sync::Arc<std::sync::Mutex<OrderedJournalState>> {
        self.ordered_journals.clone()
    }
    pub(in crate::physical_runtime) fn journal_registry(
        &self,
    ) -> &worth_store_ordered_journal::facade::OrderedJournalRegistry {
        &self.journal_registry
    }

    /// Borrows one of the home's ordered journals.
    pub fn ordered_journal(
        &self,
        name: OrderedJournalName,
    ) -> Result<OrderedJournal<'_>, OrderedJournalDenial> {
        let parts = self.admit_parts().map_err(OrderedJournalDenial::Shutdown)?;
        if !self.journal_registry.contains(name) {
            return Err(OrderedJournalDenial::Unregistered);
        }
        if parts.work_runtime.health.requires_inspection() {
            return Err(OrderedJournalDenial::ServingRequiresInspection);
        }
        Ok(OrderedJournal::new(self, name))
    }

    /// Borrows the journal of Relational's canonical commits.
    pub fn canonical_commits(&self) -> Result<OrderedJournal<'_>, OrderedJournalDenial> {
        self.ordered_journal(OrderedJournalName::relational_canonical_commits())
    }

    /// Borrows the journal of Relational's branch transitions.
    pub fn branch_transitions(&self) -> Result<OrderedJournal<'_>, OrderedJournalDenial> {
        self.ordered_journal(OrderedJournalName::relational_branch_transitions())
    }

    /// One consistent observation of committed growth at the selected root.
    /// Returns `None` if serving requires inspection, a journal is
    /// unregistered or receipts have not caught up with that root.
    pub fn ordered_journal_growth<const N: usize>(
        &self,
        journals: [OrderedJournalName; N],
    ) -> Option<[OrderedJournalGrowth; N]> {
        let parts = self.admit_parts().ok()?;
        if parts.work_runtime.health.requires_inspection()
            || journals
                .iter()
                .any(|journal| !self.journal_registry.contains(*journal))
        {
            return None;
        }
        let committed = parts.publication.committed_snapshot();
        self.journal_growth
            .snapshot()
            .observe_all(journals, committed.record_anchor_table())
    }

    /// Invalidates scheduling observations after a Home checkpoint is
    /// acknowledged. This resets derived counters and grants no coverage.
    pub fn reset_checkpoint_journal_growth(&self) {
        let Ok(parts) = self.admit_parts() else {
            return;
        };
        let mut journals = self.ordered_journal_state();
        let committed = parts.publication.committed_snapshot();
        journals.reset_growth(std::sync::Arc::new(committed.record_anchors()));
    }

    pub(in crate::physical_runtime) fn ordered_journal_state(
        &self,
    ) -> MutexGuard<'_, OrderedJournalState> {
        self.ordered_journals
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
