use worth_foundational::facade::{
    EnvironmentPosture, KeyVersion, KmsScopeName, RevealedSecret, SecretField, SecretValue,
};
use worth_query_declaration::facade::application_schema::{
    fragment::{RecordSelection, SecretFieldValueBinding},
    ApplicationBindingContext, ApplicationSchema,
};
use worth_query_execution::facade::eligibility::{
    SecretRevealDenial, WorthQueryEligibilityBasis, WorthQueryEligibilityQuestion,
};

use super::WorthQueryHostSession;
use crate::facade::{SecretRotationDenial, SecretRotationReport};
use crate::program::InstallableProgram;

/// Secret disclosure operations for an authenticated session.
///
/// A revealed value can be borrowed explicitly, but cannot be serialized.
///
/// ```
/// use worth_query_host::facade::RevealedSecret;
/// fn borrow(value: &RevealedSecret<String>) -> &str { value.expose() }
/// ```
///
/// ```compile_fail,E0277
/// use worth_query_host::facade::RevealedSecret;
/// fn requires_serialization<T: serde::Serialize>() {}
/// requires_serialization::<RevealedSecret<String>>();
/// ```
pub struct SessionSecrets<'call, 'home, S: ApplicationSchema, P> {
    pub(super) session: &'call WorthQueryHostSession<'home, S, P>,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> SessionSecrets<'_, '_, S, P> {
    /// Rewrap the declared scope's secrets at the current branch head.
    /// Retained commits keep their original envelopes and require their old keys.
    pub fn rotate_scope_keys(
        &self,
        scope: &KmsScopeName,
        new_version: KeyVersion,
    ) -> Result<SecretRotationReport, SecretRotationDenial> {
        use SecretRotationDenial as Denial;
        let authorization = P::secret_rotation_authorization().ok_or(Denial::RotationAuthorizationMissing)?;
        let global = self.session.home.global().ok_or(Denial::AccessDenied)?;
        let principal = self.session.call_principal();
        let environment = self
            .session
            .global()
            .environment(&principal)
            .map_err(|_| Denial::AccessDenied)?;
        if self.session.settings.sandboxed_environment
            || environment.is_some_and(|environment| {
                environment.isolation().posture() == EnvironmentPosture::Sandboxed
            })
        {
            return Err(Denial::AccessDenied);
        }
        let request = self.session.fresh_scope();
        let (report, wakes) = self
            .session
            .with_funded_advancement(&request, |phase| {
                global.rotate_branch_secrets(
                    self.session.home.graph_runtime(),
                    &phase,
                    self.session.branch(),
                    &request,
                    &principal,
                    &authorization,
                    (scope, new_version),
                )
            })
            .map_err(Denial::Execution)??;
        wakes.wake();
        Ok(report)
    }
}

impl<'home, S: ApplicationSchema, P> WorthQueryHostSession<'home, S, P> {
    pub fn secrets(&self) -> SessionSecrets<'_, 'home, S, P> {
        SessionSecrets { session: self }
    }
}

impl<S: ApplicationSchema, P> SessionSecrets<'_, '_, S, P> {
    /// Reveals one secret under both the entity's Read ability and the
    /// independent secret-read ability named by the column.
    pub fn reveal_field<C, A, Key, Col, T: SecretValue + 'static>(
        &self,
        entity_key: &WorthQueryEligibilityQuestion<S, C, A, Key>,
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
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        self.session
            .with_funded_advancement(&scope, |phase| {
                self.session.home.graph_runtime().reveal_secret_field(
                    &phase,
                    WorthQueryEligibilityBasis::Current(self.session.branch()),
                    &principal,
                    &scope,
                    entity_key,
                    column,
                )
            })
            .map_err(SecretRevealDenial::Execution)?
    }
}
