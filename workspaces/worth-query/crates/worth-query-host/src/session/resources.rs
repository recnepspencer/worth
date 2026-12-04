//! The installed resource family under the session's principal and execution policy.
use super::WorthQueryHostSession;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::ApplicationQueryBinding,
    application_resource::ApplicationResourceBinding,
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementDenial,
    primary_graph::{
        WorthQueryAdmittedApplicationCapabilityAccess, WorthQueryApplicationResource,
        WorthQueryApplicationResourcesRequest, WorthQueryClosedResource,
        WorthQueryResourceActionDenial,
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
        self.authority()
            .admit_read_access::<Binding, _, _, _>(access)
    }
}

pub struct SessionResources<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn resources(&self) -> SessionResources<'_, 'home, Schema, Program> {
        SessionResources { session: self }
    }

    pub fn with_resources<R>(
        &self,
        use_resources: impl FnOnce(WorthQueryApplicationResourcesRequest<'_, '_, '_, Schema>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        self.resources().with_request(use_resources)
    }
}

#[derive(Debug)]
pub enum SessionResourceCloseDenial {
    Funding(WorthQueryAdvancementDenial),
    Close(Box<WorthQueryResourceActionDenial>),
}

worth_query_admission::query_denial_report!(
    SessionResourceCloseDenial, "query.host.resources.close",
    "The resource occurrence could not close.",
    match {
        Self::Funding(cause) => (from cause),
        Self::Close(cause) => (from cause.as_ref()),
    }
);

impl<Schema: ApplicationSchema, Program> SessionResources<'_, '_, Schema, Program> {
    /// Close one retained occurrence. A pending occurrence follows its
    /// installed cancellation policy; other occurrences keep their custody.
    pub fn close_occurrence<B: ApplicationResourceBinding<Schema>>(
        &self,
        occurrence: &mut WorthQueryApplicationResource<Schema, B>,
    ) -> Result<WorthQueryClosedResource, SessionResourceCloseDenial> {
        self.with_request(|resources| {
            resources
                .close(occurrence)
                .map_err(|cause| SessionResourceCloseDenial::Close(Box::new(cause)))
        })
        .map_err(SessionResourceCloseDenial::Funding)?
    }

    /// Open the installed resource family with the session's branch, principal,
    /// cancellation, deadline and lease. Actions in one callback share its budget.
    /// Return owned custody or a staged writeback from the callback before
    /// opening another session operation.
    pub fn with_request<R>(
        &self,
        use_resources: impl FnOnce(WorthQueryApplicationResourcesRequest<'_, '_, '_, Schema>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let lease = self.session.open_lease(&scope)?;
        Ok(use_resources(
            self.session
                .home
                .graph_runtime()
                .application_resources(&principal, &scope, self.session.branch())
                .with_execution_lease(lease),
        ))
    }
}
