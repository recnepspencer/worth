//! Hydrate a retained workspace point from its admitted Signal original.
use super::{SignalDurableBranchSourcePort, SignalDurableSourceDenial as D};
use crate::branch::AdmittedSignalBranchBasis;
use worth_execution::ExecutionRequest;

impl<Dm, I, T> SignalDurableBranchSourcePort<Dm, I, T>
where
    Dm: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub fn retain_workspace_point(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        target: &AdmittedSignalBranchBasis,
    ) -> Result<(), D> {
        self.retain_workspace_point_for_cell(execution, target, target)
    }

    pub fn retain_workspace_point_for_cell(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        cell_basis: &AdmittedSignalBranchBasis,
        target: &AdmittedSignalBranchBasis,
    ) -> Result<(), D> {
        if target.0.workspace_point.get().is_some() {
            return Ok(());
        }
        let owner = self.owner()?;
        if !owner.basis_has_owner_affinity(cell_basis) || !owner.basis_has_owner_affinity(target) {
            return Err(D::ForeignBasis);
        }
        let point = target
            .0
            .recorded_workspace_point
            .get()
            .ok_or(D::ForeignBasis)?;
        let publication = self.publication.upgrade().ok_or(D::SourceNotInstalled)?;
        let (_, definition) = publication
            .read_source_point(point, execution)
            .map_err(|_| D::DescriptorMismatch)?;
        let id = cell_basis.owner_branch_id();
        let admission = owner
            .admit()
            .map_err(super::super::basis_port::denial_mapping::map_basis_admission_denial)
            .map_err(D::Admission)?;
        let cell = owner
            .lookup_cell(&admission, id)
            .map_err(|denial| super::super::owner::basis::map_basis_registry_denial(denial, id))
            .map_err(D::Observation)?;
        cell.with_workspace_state(&admission, |state| {
            state.retain_readmitted_workspace_point(
                execution,
                target,
                &definition,
                &self.vocabulary,
            )
        })
        .map_err(|_| D::DescriptorMismatch)
    }
}
