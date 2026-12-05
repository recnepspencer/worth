use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn installed_capability_plan(
        &self,
        request: &WorthQueryRetainedCapabilityRequest,
    ) -> Result<
        &super::super::super::capability_registry::WorthQueryInstalledCapabilityPlan,
        WorthQueryOperationAuthorizationDenial,
    > {
        self.authorization
            .capability_plan_by_identity(&request.capability_identity())
            .ok_or_else(|| {
                denial(
                    WorthQueryOperationAuthorizationDenialKind::Refused(
                        AuthorizationRefusal::PolicyNotInstalled,
                    ),
                    "retained-capability-request",
                )
            })
    }

    pub fn sample_capability_time(
        &self,
        installed: &super::super::super::capability_registry::WorthQueryInstalledCapabilityPlan,
    ) -> Result<
        crate::domain_computation::authorization::WorthQueryRuntimeTimeSample,
        WorthQueryOperationAuthorizationDenial,
    > {
        self.authorization_clock
            .sample(installed.request().timeline)
            .map_err(|cause| {
                WorthQueryOperationAuthorizationDenial::trusted_time_unavailable(
                    installed.contract().name(),
                    cause,
                )
            })
    }
}
