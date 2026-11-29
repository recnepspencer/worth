//! Fresh authority questions on the Session's selected product.

use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::ApplicationQueryBinding,
    application_schema::{
        ApplicationBindingContext, ApplicationOperationMarkerIdentity, ApplicationSchema,
        ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::primary_graph::WorthQueryAdmittedApplicationCapabilityAccess;
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationRequestQueryDenial, WorthQueryGovernedReadAccess,
};

use super::WorthQueryHostSession;

/// The declaration context through which a schema binds its application principals.
/// Owning a model grants no authenticated principal or operation authority.
pub trait PrincipalModel<Schema: ApplicationSchema> {
    type Context: ApplicationBindingContext<Schema>;
}

pub struct SessionAuthority<'call, 'home, Schema: ApplicationSchema, Program> {
    pub(super) session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn authority(&self) -> SessionAuthority<'_, 'home, Schema, Program> {
        SessionAuthority { session: self }
    }
}

impl<Schema: ApplicationSchema, Program> SessionAuthority<'_, '_, Schema, Program> {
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
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let request = self.session.request_as(&principal, &scope);
        self.session
            .with_funded_advancement(&scope, |phase| {
                request.admit_read_access_in_advancement::<Binding, _, _, _>(&phase, access)
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }
}
