//! Forward an observed channel call to its runtime owner.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::facade::{
    observed::{ObservedDenial, WorthQueryObservedCall, WorthQueryObservedOutcome},
    product::WorthQueryProductBranch,
};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::{
    observed::WorthObservedChannel, ApplicationSchema,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn observed_call<C: WorthObservedChannel<Schema>>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        key: C::Key,
        call: WorthQueryObservedCall<C::Value>,
    ) -> Result<WorthQueryObservedOutcome<C::Value>, ObservedDenial> {
        self.inner
            .observed_call::<C>(phase, branch, asker, request, key, call)
    }
}
