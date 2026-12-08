use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::facade::eligibility::{
    SecretRevealDenial, WorthQueryEligibilityBasis, WorthQueryEligibilityQuestion,
};
use worth_foundational::facade::{reveal_secret, RevealedSecret, SecretField, SecretValue};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::{
    fragment::{RecordSelection, SecretFieldValueBinding},
    ApplicationBindingContext, ApplicationSchema,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    #[doc(hidden)]
    pub fn reveal_secret_field<C, A, Key, Col, T: SecretValue + 'static>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        request: &WorthQueryRequestScope,
        key: &WorthQueryEligibilityQuestion<S, C, A, Key>,
        column: Col,
    ) -> Result<RevealedSecret<T>, SecretRevealDenial>
    where
        C: ApplicationBindingContext<S>,
        Key: RecordSelection,
        Key::Value: Clone,
        Col: RecordSelection<
            Entity = Key::Entity,
            Value = SecretField<T>,
            Binding = SecretFieldValueBinding<T>,
        >,
    {
        self.inner.with_admitted_secret_envelope(
            phase,
            basis,
            principal,
            request,
            key,
            column,
            reveal_secret,
        )
    }
}
