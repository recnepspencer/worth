//! Process-local observed publication under exact live-cell admission.
use super::{map_advance_admission_denial, map_advance_registry_denial, SignalBranchMutationPort};
use crate::branch::owner_services::{
    InstalledSignalObservedChannel, SignalBranchCellState, SignalObservedIngestRefusal,
    SignalObservedPublication,
};
use crate::branch::{AdmittedSignalBranchBasis, SignalBranchAdvanceDenial as Denial};
use crate::data::error::SignalError;
use crate::data::temporal::{ClockAdvanceRequest, ReadyTemporalWake};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::EntityId;

impl<D, I, E, Ctx, T> SignalBranchMutationPort<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub fn publish_observed<Value>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
        value: Value,
        sample_clock: &dyn Fn() -> Option<ClockAdvanceRequest>,
    ) -> Result<Result<SignalObservedPublication, SignalObservedIngestRefusal>, Denial>
    where
        Value: Copy + Eq + Send + Sync + 'static,
    {
        self.with_observed_cell(execution, expected, |cell| {
            cell.publish_observed(execution, channel, key, value, sample_clock)
        })
    }

    pub fn take_observed_wake(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
        sample_clock: &dyn Fn() -> Option<ClockAdvanceRequest>,
    ) -> Result<Option<ReadyTemporalWake>, Denial> {
        self.with_observed_cell(execution, expected, |cell| {
            cell.take_observed_wake(channel, key, sample_clock)
        })
    }

    fn with_observed_cell<R>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        apply: impl FnOnce(&mut SignalBranchCellState<D, I, T>) -> Result<R, SignalError>,
    ) -> Result<R, Denial> {
        let failed = |error| Denial::MutationFailedNoMovement { error };
        execution
            .consult()
            .map_err(SignalError::execution_scope_denied)
            .map_err(failed)?;
        let owner = self.upgrade_owner().map_err(Denial::OwnerUnavailable)?;
        if !owner.basis_has_owner_affinity(expected) {
            return Err(Denial::OwnerCellMisuse {
                branch_id: expected.owner_branch_id(),
            });
        }
        let admission = owner.admit().map_err(map_advance_admission_denial)?;
        let branch = expected.owner_branch_id();
        let cell = owner
            .lookup_cell(&admission, branch)
            .map_err(|cause| map_advance_registry_denial(cause, branch))?;
        cell.with_live_input_state(&admission, expected, |state| apply(state).map_err(failed))?
    }
}
