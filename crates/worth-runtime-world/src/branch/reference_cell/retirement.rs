use crate::identity::CompositeCommitIdentity;
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};

use super::policy::ReferencePolicy;
use super::{
    CompositeHistoryCatalog, ProductBranchHeadProtection, ProductBranchObservation,
    ProductBranchReferenceCell, ProductBranchReferenceCellDenial, ProductBranchReferenceImage,
    ProductBranchReferenceObservationFailure, ProductBranchReferenceSnapshot, ProductMovementPhase,
    RuntimeWorldRetentionOwner,
};

impl ProductBranchReferenceImage {
    pub(super) fn is_retired_or_retiring(&self) -> bool {
        self.protection.is_none() || self.movement.blocks_live_observation()
    }
}

/// The exact product-head custody released by one cell tombstone.
///
/// Keeping the released protection in this value lets the registry finish its
/// index transition before any retention destructor runs.
pub(crate) struct ProductBranchReferenceRetirement {
    retired_head: CompositeCommitIdentity,
    released_protection: Option<ProductBranchHeadProtection>,
}

impl ProductBranchReferenceRetirement {
    pub(crate) fn into_parts(
        self,
    ) -> (CompositeCommitIdentity, Option<ProductBranchHeadProtection>) {
        (self.retired_head, self.released_protection)
    }
}

/// Exclusive cell barrier held while a durable `BranchRetired` record is
/// published. Proven no effect clears it; unresolved or unwind keeps a
/// recovery-required barrier so no further movement can race the journal.
pub(crate) struct WorldProductRetirementPermit {
    cell: ProductBranchReferenceCell,
    armed: bool,
}

impl WorldProductRetirementPermit {
    /// Seal the reference while preserving its head, component pins and history.
    pub(crate) fn finalize_archive(mut self) -> Result<(), ProductBranchReferenceCellDenial> {
        let mut current = self.cell.state.write();
        if !matches!(current.movement, ProductMovementPhase::RetirementInFlight) {
            return Err(ProductBranchReferenceCellDenial::RecoveryRequired);
        }
        current.movement = ProductMovementPhase::Archived;
        self.armed = false;
        Ok(())
    }
    pub(crate) fn proven_no_effect(mut self) {
        let mut current = self.cell.state.write();
        if matches!(current.movement, ProductMovementPhase::RetirementInFlight) {
            current.movement = ProductMovementPhase::Idle;
        }
        self.armed = false;
    }

    pub(crate) fn finalize_retirement(mut self) -> ProductBranchReferenceRetirement {
        let mut current = self.cell.state.write();
        assert!(
            matches!(current.movement, ProductMovementPhase::RetirementInFlight),
            "durable retirement barrier must remain installed until finalization"
        );
        current.movement = ProductMovementPhase::Idle;
        let retired_head = current.snapshot.selected_commit().clone();
        let mut released_protection = current.protection.take();
        if let Some(protection) = released_protection.as_mut() {
            protection.seat_history(false);
        }
        self.armed = false;
        ProductBranchReferenceRetirement {
            retired_head,
            released_protection,
        }
    }
}

impl Drop for WorldProductRetirementPermit {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut current = self.cell.state.write();
        if matches!(current.movement, ProductMovementPhase::RetirementInFlight) {
            current.movement = ProductMovementPhase::RetirementRecoveryRequired;
        }
    }
}

impl ProductBranchReferenceCell {
    /// Archives have immutable heads. Preserve ordinary observation's history
    /// and component custody without admitting an active branch selection.
    pub(crate) fn observe_archived<D, I, T>(
        &self,
        history: &CompositeHistoryCatalog,
        retention: &RuntimeWorldRetentionOwner<D, I, T>,
    ) -> Result<ProductBranchObservation, ProductBranchReferenceObservationFailure>
    where
        D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
        I: Copy + Ord + Send + Sync + 'static,
        T: Copy + Ord + Send + Sync + 'static,
    {
        use ProductBranchReferenceObservationFailure as Failure;
        let snapshot = {
            let archived = self.state.read();
            if !archived.movement.is_archived() || archived.protection.is_none() {
                return Err(Failure::Retired);
            }
            archived.snapshot.clone()
        };
        let history = history
            .protect_explicit_commit(snapshot.commit())
            .map_err(Failure::HistoryProtection)?;
        let components = retention
            .issue_observation(snapshot.commit())
            .map_err(Failure::Retention)?;
        ProductBranchObservation::owner_issued(snapshot, components, history)
            .map_err(Failure::ObservationBinding)
    }

    pub(crate) fn inventory_head(&self) -> Option<(ProductBranchReferenceSnapshot, bool)> {
        let current = self.state.read();
        let archived = current.movement.is_archived();
        (!current.is_retired_or_retiring() || archived)
            .then(|| (current.snapshot.clone(), archived))
    }

    pub(crate) fn admits_retained_source(&self, source: &ProductBranchObservation) -> bool {
        self.inventory_head().is_some_and(|(head, archived)| {
            head.lifecycle_incarnation() == source.lifecycle_incarnation()
                && (!archived || head.matches_observation(source))
        })
    }

    pub(crate) fn is_archived(&self) -> bool {
        self.state.read().movement.is_archived()
    }

    pub(crate) fn is_checked_out(&self) -> bool {
        self.state.read().checkouts != 0
    }

    pub(crate) fn is_retired_or_retiring(&self) -> bool {
        self.state.read().is_retired_or_retiring()
    }

    /// Stop every future movement through this cell and capture its exact final
    /// commit at the same linearization point. The identity clone is prepared
    /// before product-head custody moves out of the active image.
    pub(crate) fn retire(
        &self,
        decision: Option<&ReferenceMoveDecision>,
        _admitted: &crate::head_move::HeadMoveAdmission,
    ) -> Result<ProductBranchReferenceRetirement, ProductBranchReferenceCellDenial> {
        self.retire_judged(|policy, current| {
            policy.admit(current, ReferenceMoveKind::Retire, decision)
        })
    }

    pub(super) fn retire_judged(
        &self,
        judge: impl FnOnce(
            &ReferencePolicy,
            &ProductBranchReferenceImage,
        ) -> Result<(), ProductBranchReferenceCellDenial>,
    ) -> Result<ProductBranchReferenceRetirement, ProductBranchReferenceCellDenial> {
        let mut current = self.state.write();
        if current.checkouts != 0 {
            return Err(ProductBranchReferenceCellDenial::MovementInFlight);
        }
        if let Some(denial) = current.movement.denial() {
            return Err(denial);
        }
        if current.protection.is_some() {
            judge(&self.policy, &current)?;
        }
        let retired_head = current.snapshot.selected_commit().clone();
        let mut released_protection = current.protection.take();
        if let Some(protection) = released_protection.as_mut() {
            protection.seat_history(false);
        }
        Ok(ProductBranchReferenceRetirement {
            retired_head,
            released_protection,
        })
    }

    /// Block all future movements on this cell and return its exact current
    /// head snapshot for durable `BranchRetired` publication. The rules are
    /// judged here, where the head can no longer move before it is durable.
    pub(crate) fn begin_durable_retirement(
        &self,
        decision: Option<&ReferenceMoveDecision>,
        _admitted: &crate::head_move::HeadMoveAdmission,
    ) -> Result<
        (WorldProductRetirementPermit, ProductBranchReferenceSnapshot),
        ProductBranchReferenceCellDenial,
    > {
        let mut current = self.state.write();
        if current.checkouts != 0 {
            return Err(ProductBranchReferenceCellDenial::MovementInFlight);
        }
        if current.protection.is_none() {
            return Err(ProductBranchReferenceCellDenial::Retired);
        }
        if let Some(denial) = current.movement.denial() {
            return Err(denial);
        }
        self.policy
            .admit(&current, ReferenceMoveKind::Retire, decision)?;
        let snapshot = current.snapshot.clone();
        current.movement = ProductMovementPhase::RetirementInFlight;
        Ok((
            WorldProductRetirementPermit {
                cell: self.clone(),
                armed: true,
            },
            snapshot,
        ))
    }
}

#[cfg(test)]
#[path = "retirement_tests.rs"]
mod tests;
