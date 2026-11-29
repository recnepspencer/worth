//! The installed resource family under the session's principal and execution policy.
use super::WorthQueryHostSession;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::ApplicationQueryBinding,
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementDenial,
    primary_graph::{
        WorthQueryAdmittedApplicationCapabilityAccess, WorthQueryApplicationResourcesRequest,
    },
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationRequestQueryDenial, WorthQueryGovernedReadAccess,
};

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    /// Freshly admit the declared capability for this Session's principal and branch.
    pub fn admit_read_access<Binding, Capability, Operation, Input>(
        &self,
        access: &WorthQueryGovernedReadAccess<Schema, Capability, Operation, Input>,
    ) -> Result<
        WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        Binding: ApplicationQueryBinding<Schema>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability> + Clone + 'static,
    {
        let scope = self.fresh_scope();
        let principal = self.call_principal();
        let request = self.request_as(&principal, &scope);
        self.with_funded_advancement(&scope, |phase| {
            request.admit_read_access_in_advancement::<Binding, _, _, _>(&phase, access)
        })
        .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }

    /// Open the installed resource family with the session's branch, principal,
    /// cancellation, deadline and lease. Actions in one callback share its budget.
    /// Return owned custody or a staged writeback from the callback before
    /// opening another session operation.
    pub fn with_resources<R>(
        &self,
        use_resources: impl FnOnce(WorthQueryApplicationResourcesRequest<'_, '_, '_, Schema>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let scope = self.fresh_scope();
        let principal = self.call_principal();
        let lease = self.open_lease(&scope)?;
        Ok(use_resources(
            self.home
                .primary_graph()
                .application_resources(&principal, &scope, self.branch())
                .with_execution_lease(lease),
        ))
    }
}
