//! Capture and retain an exact root at the observation owner's boundary.
use crate::internal_port::mvcc::observation::RelationalBranchObservationOwnerPort as _;
use crate::visibility::materialization::read_records::projection::{
    ProjectionInputs, VisibilityProjectionView,
};

impl VisibilityProjectionView {
    pub(crate) fn retain_exact_basis(
        &self,
    ) -> Option<crate::history::retention::VisibilitySnapshotBasis> {
        match self.snapshot_basis() {
            crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis) => {
                Some(basis.clone())
            }
            crate::visibility::snapshot_states::SnapshotStateBasis::Historical(_) => None,
        }
    }
}

impl VisibilityProjectionView {
    pub(crate) fn from_observation(
        inputs: ProjectionInputs<'_>,
        observation: &crate::mvcc::observation::RelationalBranchObservation,
    ) -> Result<Self, crate::branch::basis_denial::RelationalBranchBasisDenial> {
        observation.readable_root(inputs.runtime_identity)?;
        let basis =
            crate::history::retention::VisibilitySnapshotBasis::from_observation(observation);
        Ok(VisibilityProjectionView::new(
            inputs,
            crate::visibility::snapshot_states::SnapshotStateBasis::Exact(basis),
        ))
    }
}
