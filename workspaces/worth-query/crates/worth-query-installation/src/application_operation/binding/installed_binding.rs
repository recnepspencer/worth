use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationBindingDescriptor,
        ApplicationMutationScopeContract,
    },
    application_schema::{ApplicationOperationRef, ApplicationSchema},
};

use crate::{
    application_principal_binding::WorthQueryInstalledPrincipalBinding,
    application_schema::WorthQueryInstalledApplicationSchema,
};

use super::super::{
    WorthQueryApplicationOperationInstallationDenial,
    WorthQueryApplicationOperationInstallationDenialKind as DenialKind,
    WorthQueryInstalledApplicationOperation,
};
use super::WorthQueryCompiledApplicationMutationBinding;

pub type WorthQueryInstalledBoundMutationOperation<Schema, Binding> =
    WorthQueryInstalledApplicationOperation<
        Schema,
        <Binding as ApplicationMutationBinding<Schema>>::Operation,
        <Binding as ApplicationMutationBinding<Schema>>::Input,
    >;

pub type WorthQueryInstalledBoundMutationPrincipal<Schema, Binding> =
    WorthQueryInstalledPrincipalBinding<
        Schema,
        <Binding as ApplicationMutationBinding<Schema>>::PrincipalBinding,
        <Binding as ApplicationMutationBinding<Schema>>::Mapping,
        <Binding as ApplicationMutationBinding<Schema>>::Principal,
        <Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        <Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentityBinding,
    >;

/// Callback-free installed meaning for one exact application mutation binding.
pub struct WorthQueryInstalledApplicationMutationBinding<Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    operation: WorthQueryInstalledBoundMutationOperation<Schema, Binding>,
    principal: Arc<WorthQueryInstalledBoundMutationPrincipal<Schema, Binding>>,
    meaning: Arc<WorthQueryCompiledApplicationMutationBinding>,
}

impl<Schema, Binding> WorthQueryInstalledApplicationMutationBinding<Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    pub(crate) fn matches_issuing_schema(
        &self,
        schema: &WorthQueryInstalledApplicationSchema<Schema>,
    ) -> bool {
        let identity = schema.binding_identity();
        self.operation.binding_identity() == &identity
            && self.principal.binding_identity() == &identity
            && self.operation.owner() == schema.owner()
            && self.principal.owner() == schema.owner()
            && self.operation.schema_name() == schema.schema_name()
            && self.principal.schema_name() == schema.schema_name()
            && schema
                .mutation_catalog
                .contains_exact_binding(Binding::IDENTITY, &self.meaning)
    }

    pub fn identity(&self) -> &str {
        Binding::IDENTITY
    }

    pub fn operation(&self) -> &WorthQueryInstalledBoundMutationOperation<Schema, Binding> {
        &self.operation
    }

    pub fn into_operation(self) -> WorthQueryInstalledBoundMutationOperation<Schema, Binding> {
        self.operation
    }

    pub fn principal_binding(&self) -> &WorthQueryInstalledBoundMutationPrincipal<Schema, Binding> {
        &self.principal
    }

    pub fn scope_contract(&self) -> &ApplicationMutationScopeContract {
        self.meaning.scope()
    }

    pub fn result_identity(&self) -> &str {
        self.meaning.descriptor().result_identity().as_str()
    }

    /// Stable handler identity used by the execution owner to bind custody.
    /// Installation retains no handler value or callback.
    pub fn handler_identity(&self) -> &str {
        self.meaning.descriptor().handler().identity()
    }

    pub fn correction_binding(
        &self,
    ) -> Option<&crate::application_aftermath::InstalledCorrectionBinding> {
        self.meaning.correction_binding()
    }

    pub fn idempotency_identity(&self) -> &str {
        self.meaning.descriptor().idempotency().identity()
    }
    pub fn retain_correction_binding(
        &self,
    ) -> Option<std::sync::Arc<crate::application_aftermath::InstalledCorrectionBinding>> {
        self.meaning.retain_correction_binding()
    }

    pub fn retain_inspection_disclosure(
        &self,
    ) -> Option<std::sync::Arc<crate::application_operation::InstalledSourceDisclosureBinding>>
    {
        self.meaning.retain_inspection_disclosure()
    }
}

impl<Schema> WorthQueryInstalledApplicationSchema<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn installed_mutation_binding<Binding>(
        &self,
    ) -> Result<
        WorthQueryInstalledApplicationMutationBinding<Schema, Binding>,
        WorthQueryApplicationOperationInstallationDenial,
    >
    where
        Binding: ApplicationMutationBinding<Schema>,
    {
        let operation_ref =
            ApplicationOperationRef::<Schema, Binding::Operation, Binding::Input>::from_declaration;
        if let Some((meaning, principal, slot)) = self.mutation_bindings.reuse::<Schema, Binding>()
        {
            return Ok(WorthQueryInstalledApplicationMutationBinding {
                operation: WorthQueryInstalledApplicationOperation::from_slot(
                    &self.operation_catalog,
                    slot,
                    meaning.descriptor().operation_name(),
                )?,
                principal,
                meaning,
            });
        }
        let requested = Binding::descriptor();
        let installed = self
            .mutation_catalog
            .get_binding(Binding::IDENTITY)
            .ok_or_else(|| denial(DenialKind::MutationBindingNotInstalled, Binding::IDENTITY))?;
        validate_requested_meaning(installed.descriptor(), &requested)?;
        let operation = self.installed_operation(operation_ref())?;
        let principal = self
            .principal_binding(Binding::principal_binding())
            .map_err(|_| {
                denial(
                    DenialKind::MutationBindingPrincipalMeaningChanged,
                    Binding::IDENTITY,
                )
            })?;
        let principal = Arc::new(principal);
        self.mutation_bindings.remember::<Schema, Binding>(
            &installed,
            &principal,
            operation.slot_id(),
        );
        Ok(WorthQueryInstalledApplicationMutationBinding {
            operation,
            principal,
            meaning: installed,
        })
    }
}

fn validate_requested_meaning(
    installed: &ApplicationMutationBindingDescriptor,
    requested: &ApplicationMutationBindingDescriptor,
) -> Result<(), WorthQueryApplicationOperationInstallationDenial> {
    if installed.operation_name() != requested.operation_name()
        || installed.operation_type() != requested.operation_type()
        || installed.input_identity() != requested.input_identity()
        || installed.input_binding_type() != requested.input_binding_type()
        || installed.input_type() != requested.input_type()
    {
        return Err(denial(
            DenialKind::MutationBindingOperationMeaningChanged,
            requested.identity(),
        ));
    }
    if installed.principal() != requested.principal() {
        return Err(denial(
            DenialKind::MutationBindingPrincipalMeaningChanged,
            requested.identity(),
        ));
    }
    if installed.result_identity() != requested.result_identity()
        || installed.result_binding_type() != requested.result_binding_type()
        || installed.result_type() != requested.result_type()
    {
        return Err(denial(
            DenialKind::MutationBindingResultMeaningChanged,
            requested.identity(),
        ));
    }
    if installed.scope_entity() != requested.scope_entity()
        || installed.scope() != requested.scope()
    {
        return Err(denial(
            DenialKind::MutationBindingScopeMeaningChanged,
            requested.identity(),
        ));
    }
    if installed.handler() != requested.handler()
        || installed.denial_binding_type() != requested.denial_binding_type()
        || installed.description().denial_identity() != requested.description().denial_identity()
    {
        return Err(denial(
            DenialKind::MutationBindingHandlerMeaningChanged,
            requested.identity(),
        ));
    }
    if installed.output_contract_type() != requested.output_contract_type()
        || installed.output_roles() != requested.output_roles()
        || installed.output_role_families() != requested.output_role_families()
    {
        return Err(denial(
            DenialKind::MutationBindingOutputMeaningChanged,
            requested.identity(),
        ));
    }
    if installed.idempotency() != requested.idempotency() {
        return Err(denial(
            DenialKind::MutationBindingIdempotencyMeaningChanged,
            requested.identity(),
        ));
    }
    if installed != requested {
        return Err(denial(
            DenialKind::MutationBindingMeaningChanged,
            requested.identity(),
        ));
    }
    Ok(())
}

fn denial(kind: DenialKind, subject: &str) -> WorthQueryApplicationOperationInstallationDenial {
    WorthQueryApplicationOperationInstallationDenial::new(kind, subject)
}
use std::sync::Arc;
