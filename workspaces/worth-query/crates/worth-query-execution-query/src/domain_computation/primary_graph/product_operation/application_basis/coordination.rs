use super::*;
use crate::domain_computation::primary_graph::application_query::resource_lifecycle::WorthQueryApplicationBasisLease;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_runtime_world::facade::ProductBranchObservation;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn retain_product_application_basis(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: &ProductBranchObservation,
    ) -> Result<WorthQueryApplicationBasisLease, WorthQueryProductBranchAdmissionDenial> {
        if observation.owner_identity() != self.product_runtime.owner_ref().owner_identity() {
            return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::ForeignOwner,
            ));
        }
        let mut lease = self
            .basis_leases
            .register(
                execution,
                observation.basis().relational_basis().clone(),
                self.primary_provider.graph_ref().clone(),
            )
            .map_err(map_registration_denial)?;
        lease.bind_product_observation(observation);
        Ok(lease)
    }
}
