//! Select the required field generation using the installed observation.
use super::super::live_access::IndexAuthority;
use super::field_request;
use crate::branch::basis::AdmittedRelationalBranchBasis;
use crate::indexes::data::*;
use worth_execution::ExecutionRequest;

impl IndexAuthority<'_> {
    /// Ensure one field generation from an exact root or authentic fork seed.
    pub fn ensure_field_index_for_basis(
        &self,
        index: DerivedIndexId,
        basis: &AdmittedRelationalBranchBasis,
        budget: DerivedIndexMaintenanceBudget,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), DerivedIndexMaintenanceDenial> {
        self.ensure_selected_fields(&[index], false, basis, budget, execution)
    }

    /// Lazily refresh only the stale, selected EntityField indexes for this
    /// basis. Repeated selections are deduplicated before any lookup.
    pub fn ensure_selected_entity_field_indexes_for_basis(
        &self,
        indexes: &[DerivedIndexId],
        basis: &AdmittedRelationalBranchBasis,
        budget: DerivedIndexMaintenanceBudget,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), DerivedIndexMaintenanceDenial> {
        self.ensure_selected_fields(indexes, true, basis, budget, execution)
    }

    fn ensure_selected_fields(
        &self,
        input: &[DerivedIndexId],
        entity_only: bool,
        basis: &AdmittedRelationalBranchBasis,
        budget: DerivedIndexMaintenanceBudget,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), DerivedIndexMaintenanceDenial> {
        field_request::ensure_selected_field_indexes_for_basis(
            &self.runtime.indexes,
            input,
            entity_only,
            basis,
            budget,
            execution,
            |observation| {
                self.runtime
                    .read_truth()
                    .project_observation(observation)
                    .map_err(DerivedIndexMaintenanceDenialKind::Basis)?;
                if entity_only && observation.commit_id().is_some() {
                    self.runtime
                        .indexes
                        .definition_read_binding()
                        .demand_checkpoint_image(execution)
                        .map_err(|cause| {
                            DerivedIndexMaintenanceDenialKind::Execution(cause.into())
                        })?;
                }
                Ok(())
            },
            |request, work| self.prepare_basis_refresh(request, basis, None, work, execution),
        )
    }
}
