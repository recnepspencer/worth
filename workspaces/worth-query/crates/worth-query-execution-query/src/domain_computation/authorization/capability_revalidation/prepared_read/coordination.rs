use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn refresh_capability_authorization_for_prepared_read(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        authorization: &mut WorthQueryRetainedCapabilityAuthorization,
        reserved: &crate::domain_computation::provider_session::WorthQueryPreparedProductReadSessionIdentity,
        product: &crate::basis::WorthQueryProductObservationLease,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        self.refresh_capability_authorization(
            execution,
            &mut authorization.refresh(),
            reserved.identity(),
            product,
        )
    }
}
