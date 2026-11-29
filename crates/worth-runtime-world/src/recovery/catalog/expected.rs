//! The expected observation remains held by each original recovery row.
use super::*;
use crate::branch::ProductBranchObservation;
use crate::recovery::RuntimeWorldRecoveryDenial as Denial;

impl ProductUnpublishedRecoveryCatalog {
    pub(crate) fn reclaim_expected(
        &self,
        handle: &ProductUnpublishedRecoveryHandle,
    ) -> Result<ProductBranchObservation, Denial> {
        self.admit_handle(handle)?;
        self.materialize_abandoned(handle.identity());
        let state = self.locked_state();
        match state.slots.get(handle.identity()) {
            Some(RecoveryEntry::Retained(record)) => Ok(record.expected_head.clone()),
            Some(RecoveryEntry::Recovered(record)) => Ok(record.expected.clone()),
            Some(RecoveryEntry::RecoveredCreation(record)) => Ok(record.source.clone()),
            Some(RecoveryEntry::Busy | RecoveryEntry::Active(_)) => Err(Denial::Busy),
            None => Err(Denial::MissingRecord),
        }
    }
}
