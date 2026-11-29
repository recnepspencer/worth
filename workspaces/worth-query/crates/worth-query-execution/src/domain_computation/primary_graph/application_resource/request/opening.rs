//! Keep callback output custody even when the original advancement handoff stops.
use super::super::stop::WorthQueryResourceActionDenial;
use super::*;
use crate::domain_computation::primary_graph::application_contribution::WorthQueryAdvancementDenial;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;

impl<Schema: ApplicationSchema> WorthQueryApplicationResourcesRequest<'_, '_, '_, Schema> {
    pub(super) fn open<T>(
        &self,
        body: impl FnOnce(&worth_execution::ExecutionRequest<'_, '_>) -> Result<T, ResourceCause>,
    ) -> Result<T, ResourceCause> {
        let mut completed = None;
        let run =
            |phase: crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>| {
                completed = Some(
                    match phase.checked_execution_request_for(
                        self.runtime.inner.runtime.product_runtime_ref(),
                    ) {
                        Ok(execution) => body(&execution),
                        Err(cause) => Err(ResourceCause::Advancement(cause)),
                    },
                );
            };
        let handoff = match &self.lease {
            Some(lease) => self.runtime.with_funded_application_advancement(
                self.request,
                worth_execution::ExecutionAllocationPolicy::Execution(lease),
                run,
            ),
            None => self.runtime.with_application_advancement(self.request, run),
        };
        match (handoff, completed) {
            (Ok(()), Some(result)) => result,
            (Err(WorthQueryAdvancementDenial::NestedStopped), Some(Err(cause))) => Err(cause),
            (Err(cause), _) => Err(ResourceCause::Advancement(cause)),
            (Ok(()), None) => {
                unreachable!("successful original advancement invokes Resource action")
            }
        }
    }

    pub(super) fn denial(cause: ResourceCause) -> WorthQueryResourceActionDenial {
        cause.into()
    }
}
