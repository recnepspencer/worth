//! Rebuild selected history in an unexposed owner; never execute a live CAS and
//! never judge again what the journal shows was decided.
use super::*;
impl ProductBranchReferenceCell {
    pub(crate) fn restore_readmitted(
        &self,
        record: &crate::history::ReadmittedPublicationRecord,
        successor: ProductBranchHeadProtection,
    ) -> Result<(), ProductBranchHeadProtection> {
        let mut current = self.state.write();
        if current.snapshot != record.before
            || successor.snapshot() != &record.after
            || current.movement.denial().is_some()
            || current.protection.is_none()
            || super::successor_validation::validate_successor_snapshot(
                &current.snapshot,
                &record.after,
            )
            .is_err()
        {
            return Err(successor);
        }
        let retired = current.protection.replace(successor);
        current.snapshot = record.after.clone();
        self.policy.advanced(&current);
        // Existing seat accounting follows the selected recovered head.
        if let Some(protection) = current.protection.as_mut() {
            protection.seat_history(true);
        }
        drop(current);
        drop(retired);
        Ok(())
    }

    pub(crate) fn restore_readmitted_horizon(
        &self,
        before: &ProductBranchReferenceSnapshot,
        successor: ProductBranchHeadProtection,
    ) -> Result<(), ProductBranchHeadProtection> {
        let mut current = self.state.write();
        if current.snapshot != *before
            || current.movement.denial().is_some()
            || current.protection.is_none()
            || successor.snapshot().generation().get() <= current.snapshot.generation().get()
        {
            return Err(successor);
        }
        let after = successor.snapshot().clone();
        let retired = current.protection.replace(successor);
        current.snapshot = after;
        self.policy.advanced(&current);
        if let Some(protection) = current.protection.as_mut() {
            protection.seat_history(true);
        }
        drop(current);
        drop(retired);
        Ok(())
    }

    /// Replay a recorded archive. The authority that decided it may be gone.
    pub(crate) fn restore_archived(&self) -> Result<(), ProductBranchReferenceCellDenial> {
        let mut current = self.state.write();
        if current.protection.is_none() {
            return Err(ProductBranchReferenceCellDenial::Retired);
        }
        if let Some(denial) = current.movement.denial() {
            return Err(denial);
        }
        current.movement = ProductMovementPhase::Archived;
        Ok(())
    }

    /// Replay a recorded retirement. The rules that allowed it may have changed.
    pub(crate) fn restore_retired(
        &self,
    ) -> Result<ProductBranchReferenceRetirement, ProductBranchReferenceCellDenial> {
        self.retire_judged(|_, _| Ok(()))
    }

    /// Replay the policy the journal last recorded for this reference.
    pub(crate) fn restore_recorded_policy(&self, recorded: policy::ReferencePolicyState) {
        self.restore_policy(recorded);
    }
}
