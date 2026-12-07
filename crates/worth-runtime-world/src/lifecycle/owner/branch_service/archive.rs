//! Archive a product reference while retaining its exact head and provenance.
use super::*;
use crate::branch::{
    ProductBranchReferenceCellDenial as CellDenial, RuntimeWorldBranchArchiveDenial as Denial,
};
use crate::durability::{
    WorldArtifactInput, WorldBranchClosure, WorldDurableArtifact,
    WorldDurablePublicationStop as Stop, WorldDurableSettlementStop as Settlement, WorldHeadInput,
};
use worth_execution::ExecutionRequest;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn observe_archived_branch(
        &self,
        request: &ExecutionRequest<'_, '_>,
        occurrence: ProductBranchIncarnation,
    ) -> Result<ProductBranchObservation, Denial> {
        if occurrence.owner_identity() != self.owner_identity() {
            return Err(Denial::BranchUnavailable);
        }
        if !self.branch_service_is_available() {
            return Err(Denial::OwnerUnavailable);
        }
        let _operation = self
            .reserve_creation_operation()
            .map_err(|()| Denial::OwnerUnavailable)?;
        super::port::admit_branch_gesture(request).map_err(Denial::Request)?;
        let cell = self
            .state
            .branches
            .branch_cell_by_lifecycle(occurrence)
            .ok_or(Denial::BranchUnavailable)?;
        cell.observe_archived(&self.state.history, &self.state.retention)
            .map_err(|cause| Denial::Observation(super::map_observation_denial(cause)))
    }

    pub(super) fn archive_branch(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        occurrence: ProductBranchIncarnation,
    ) -> Result<ProductBranchReferenceSnapshot, Denial> {
        if occurrence.owner_identity() != self.owner_identity() {
            return Err(Denial::BranchUnavailable);
        }
        if !self.branch_service_is_available() {
            return Err(Denial::OwnerUnavailable);
        }
        let _calls = self
            .state
            .operation
            .call_exclusion
            .try_write()
            .map_err(|_| Denial::Busy)?;
        // Publications can hold component effects before installing a cell
        // movement permit. The existing call fence covers that interval.
        if self
            .state
            .operation
            .state
            .try_lock()
            .map_err(|_| Denial::Busy)?
            .active
            != 0
        {
            return Err(Denial::Busy);
        }
        if self.state.recovery.snapshot().installed != 0 {
            return Err(Denial::RecoveryPending);
        }
        if !self.branch_service_is_available() {
            return Err(Denial::OwnerUnavailable);
        }
        let _root_movement = self
            .state
            .branches
            .root_movement
            .try_lock()
            .map_err(|_| Denial::Busy)?;
        if self.state.branches.is_primary(occurrence) {
            return Err(Denial::PrimaryBranch);
        }
        if self.state.branches.root_occurrence() == Some(occurrence) {
            return Err(Denial::ActiveBranch);
        }
        let cell = self
            .state
            .branches
            .branch_cell_by_lifecycle(occurrence)
            .ok_or(Denial::BranchUnavailable)?;
        if cell.is_archived() {
            return Err(Denial::AlreadyArchived);
        }
        if cell.is_checked_out() {
            return Err(Denial::ActiveBranch);
        }
        super::port::admit_branch_gesture(execution).map_err(Denial::Request)?;
        let (permit, snapshot) = cell
            .begin_durable_retirement(None, &crate::head_move::head_unchanged())
            .map_err(|denial| match denial {
                CellDenial::RecoveryRequired => Denial::ReopenRequired,
                CellDenial::MovementInFlight => Denial::Busy,
                CellDenial::Protection(denial) => Denial::Protection(denial),
                _ => Denial::BranchUnavailable,
            })?;
        if let Some(binding) = self.state.durable.as_ref() {
            let subject = WorldHeadInput::from_snapshot(&snapshot).and_then(|head| {
                WorldDurableArtifact::from_input(
                    WorldArtifactInput::BranchClosed {
                        head,
                        retiring_incarnation: binding.binding().incarnation(),
                        closure: WorldBranchClosure::Archived,
                        movement: None,
                    },
                    execution,
                )
            });
            let subject = match subject {
                Ok(subject) => subject,
                Err(cause) => {
                    permit.proven_no_effect();
                    return Err(Denial::Durable(cause));
                }
            };
            match binding.publish_until_settled(&subject, execution, None) {
                Ok(_) => {}
                Err(Settlement::Publication(Stop::Refused(refusal))) => {
                    permit.proven_no_effect();
                    return Err(Denial::Durable(refusal.into_cause()));
                }
                Err(Settlement::Publication(Stop::Busy)) => {
                    permit.proven_no_effect();
                    return Err(Denial::Busy);
                }
                Err(Settlement::Publication(Stop::BlockedByPriorBarrier { .. })) => {
                    permit.proven_no_effect();
                    return Err(Denial::ReopenRequired);
                }
                Err(Settlement::PendingRequest(cause)) => {
                    return Err(Denial::PendingRequest(cause))
                }
                Err(Settlement::Publication(_)) => return Err(Denial::ReopenRequired),
            }
        } else if let Err(cause) = execution.consult() {
            permit.proven_no_effect();
            return Err(Denial::Request(cause));
        }
        permit
            .finalize_archive()
            .map_err(|_| Denial::ReopenRequired)?;
        Ok(snapshot)
    }
}
