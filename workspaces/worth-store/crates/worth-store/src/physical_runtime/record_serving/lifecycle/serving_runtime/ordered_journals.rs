//! The serving runtime's ordered journals: borrowed by name, with the
//! per-journal unresolved state that outlives each borrow until reopen.

use std::sync::MutexGuard;

use super::ServingPhysicalRuntime;
use crate::physical_runtime::ordered_journal::OrderedJournalState;
use crate::physical_runtime::{
    OrderedJournal, OrderedJournalDenial, OrderedJournalGrowth, OrderedJournalName,
};

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime) fn ordered_journal_owner(
        &self,
    ) -> std::sync::Arc<std::sync::Mutex<OrderedJournalState>> {
        self.ordered_journals.clone()
    }
    pub(in crate::physical_runtime) fn journal_registry(
        &self,
    ) -> &crate::physical_runtime::OrderedJournalRegistry {
        &self.journal_registry
    }

    /// Borrows one of the home's ordered journals.
    pub fn ordered_journal(
        &self,
        name: OrderedJournalName,
    ) -> Result<OrderedJournal<'_>, OrderedJournalDenial> {
        if !self.journal_registry.contains(name) {
            return Err(OrderedJournalDenial::Unregistered);
        }
        if self.parts.work_runtime.health.requires_inspection() {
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

    /// One consistent observation of each named journal's committed growth,
    /// without a request, reader or wait: `None` while serving requires
    /// inspection, either owner is busy, a journal is unregistered, or any
    /// tally differs from the selected root.
    pub fn ordered_journal_growth<const N: usize>(
        &self,
        journals: [OrderedJournalName; N],
    ) -> Option<[OrderedJournalGrowth; N]> {
        if self.parts.work_runtime.health.requires_inspection() {
            return None;
        }
        if journals
            .iter()
            .any(|journal| !self.journal_registry.contains(*journal))
        {
            return None;
        }
        let state = match self.ordered_journals.try_lock() {
            Ok(state) => state,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        let anchors = self.parts.publication.try_record_anchors()?;
        let mut observed = journals.map(|_| None);
        for (slot, journal) in observed.iter_mut().zip(journals) {
            *slot = Some(state.observe_growth(journal, anchors.generation(journal.anchor()))?);
        }
        Some(observed.map(|growth| growth.expect("every journal was observed")))
    }

    pub(in crate::physical_runtime) fn ordered_journal_state(
        &self,
    ) -> MutexGuard<'_, OrderedJournalState> {
        self.ordered_journals
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
