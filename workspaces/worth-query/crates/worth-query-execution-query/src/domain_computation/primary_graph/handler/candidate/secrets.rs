use std::sync::Arc;

use worth_foundational::facade::{KmsScopeName, SecretField, SecretInput};
use worth_query_declaration::facade::application_schema::{
    fragment::{RecordSelection, SecretFieldValueBinding},
    OperationWrites,
};
use worth_query_installation::facade::OperationCreates;
use worth_relational::facade::transactions::PendingSecretField;

use super::*;

impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> CandidateWriter<'_, S, B> {
    /// Sets a secret on a target observed by the action's decision reader.
    pub fn write_secret_field<E, F, T: 'static>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<S, E>,
        field: F,
        input: &SecretInput<T>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        F: RecordSelection<
            Entity = E,
            Value = SecretField<T>,
            Binding = SecretFieldValueBinding<T>,
        >,
        F::WriteMarker: OperationWrites<B::Operation>,
    {
        let pending = self.secret_to_seal(field, input)?;
        self.candidate
            .write_secret_candidate(target, field.identity(), pending)
    }

    /// Initializes a secret when the creation owner issues its native identity.
    pub fn initialize_secret_field<E, F, T: 'static>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<S, E>,
        field: F,
        input: &SecretInput<T>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        E: OperationCreates<B::Operation>,
        F: RecordSelection<
            Entity = E,
            Value = SecretField<T>,
            Binding = SecretFieldValueBinding<T>,
        >,
    {
        let pending = self.secret_to_seal(field, input)?;
        self.candidate
            .initialize_secret_candidate(target, field.identity(), pending)
    }

    fn secret_to_seal<T>(
        &self,
        field: impl RecordSelection,
        input: &SecretInput<T>,
    ) -> Result<PendingSecretField, WorthQueryApplicationAttemptDenial> {
        use WorthQueryApplicationAttemptDenialKind as Kind;
        let denied =
            || WorthQueryApplicationAttemptDenial::new(Kind::UndeclaredEffect, field.field());
        let declaration = field
            .installed(self.value_bindings.fragments())
            .map_err(|_| denied())?
            .secret()
            .ok_or_else(denied)?;
        let scope = KmsScopeName::new(declaration.kms_scope).ok_or_else(denied)?;
        let (home, provider) = self.secret_custody.ok_or_else(|| {
            WorthQueryApplicationAttemptDenial::new(Kind::KmsUnavailable, field.field())
        })?;
        Ok(PendingSecretField::new(
            Arc::clone(provider),
            home,
            scope,
            input.lend_to_sealer(),
        ))
    }
}
