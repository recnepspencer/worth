//! Admit a reading's installed topology against one exact serving basis.
use super::{
    compare_descriptor_with_observation, map_basis_admission_denial, map_basis_registry_denial,
    map_observation_readmission_denial, AdmittedSignalBranchBasis,
    SignalBranchBasisObservationDenial, SignalBranchBasisPort, SignalBranchBasisReadmissionDenial,
};
use crate::durability::overlay::InstalledSignalReading;

impl<D, I, T> SignalBranchBasisPort<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    pub fn admit_reading_topology(
        &self,
        basis: &AdmittedSignalBranchBasis,
        reading: &InstalledSignalReading,
    ) -> Result<(), SignalBranchBasisReadmissionDenial> {
        self.compare_current_exact(basis)?;
        let owner = self
            .upgrade_owner()
            .map_err(SignalBranchBasisReadmissionDenial::OwnerUnavailable)?;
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
            reading
                .validate_graph(state.state().graph())
                .map_err(invalid)
        })
        .map_err(map)?
    }
}
