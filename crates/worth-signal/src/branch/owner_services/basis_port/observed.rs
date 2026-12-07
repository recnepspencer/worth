//! Read-only observed input loans on the selected live branch.
use super::{
    compare_descriptor_with_observation, map_basis_admission_denial, map_basis_registry_denial,
    map_observation_readmission_denial, AdmittedSignalBranchBasis,
    SignalBranchBasisObservationDenial, SignalBranchBasisPort,
    SignalBranchBasisReadmissionDenial as Denial,
};
use crate::branch::owner_services::{
    InstalledSignalObservedChannel, SignalBranchCellState, SignalObservedValue,
};
use crate::data::error::SignalError;
use crate::data::temporal::ClockTick;
use worth_foundational::facade::EntityId;

impl<D, I, T> SignalBranchBasisPort<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    pub fn observed_value<Value>(
        &self,
        basis: &AdmittedSignalBranchBasis,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
    ) -> Result<SignalObservedValue<Value>, Denial>
    where
        Value: Copy + Eq + Send + Sync + 'static,
    {
        self.inspect_observed(basis, |cell| cell.observed_value(channel, key))
    }

    pub fn observed_deadline(
        &self,
        basis: &AdmittedSignalBranchBasis,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
    ) -> Result<Option<ClockTick>, Denial> {
        self.inspect_observed(basis, |cell| cell.observed_deadline(channel, key))
    }

    fn inspect_observed<R>(
        &self,
        basis: &AdmittedSignalBranchBasis,
        inspect: impl FnOnce(&SignalBranchCellState<D, I, T>) -> Result<R, SignalError>,
    ) -> Result<R, Denial> {
        self.compare_current_exact(basis)?;
        let owner = self.upgrade_owner().map_err(Denial::OwnerUnavailable)?;
        let admission = owner.admit().map_err(map_basis_admission_denial)?;
        let branch = basis.owner_branch_id();
        let map = |denial| map_observation_readmission_denial(&owner, &admission, denial, branch);
        let cell = owner
            .lookup_cell(&admission, branch)
            .map_err(|denial| map(map_basis_registry_denial(denial, branch)))?;
        cell.inspect_live_state(&admission, |state| {
            let invalid =
                |error| map(SignalBranchBasisObservationDenial::InvalidOwnerObservation { error });
            let observed = state.observation().map_err(invalid)?;
            compare_descriptor_with_observation(basis.descriptor(), &observed)?;
            inspect(state).map_err(invalid)
        })
        .map_err(map)?
    }
}
