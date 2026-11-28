//! Live diagnostics through the same weak branch owner as basis observation.
use super::{
    map_managed_observation_admission_denial, SignalBranchBasisObservationDenial as Denial,
    SignalBranchBasisPort,
};
use crate::branch::ManagedSignalBranchReference;
use crate::facade::SignalRuntimeDiagnosticsSummary;

impl<D, I, T> SignalBranchBasisPort<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    /// Materializes the current diagnostic summary of one admitted live branch.
    pub fn materialize_runtime_diagnostics(
        &self,
        reference: &ManagedSignalBranchReference,
    ) -> Result<SignalRuntimeDiagnosticsSummary, Denial> {
        let owner = self.upgrade_owner().map_err(Denial::OwnerUnavailable)?;
        let (admission, cell) = owner
            .admit_managed_branch_reference(reference)
            .map_err(map_managed_observation_admission_denial)?;
        cell.inspect_live_state(&admission, |state| state.state().runtime_diagnostics())
    }
}
