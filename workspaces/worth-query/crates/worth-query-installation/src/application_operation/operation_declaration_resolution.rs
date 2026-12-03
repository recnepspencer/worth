use worth_query_declaration::facade::application_schema::{
    ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationSchemaMember,
    ApplicationStructuredValueBinding,
};

use super::installed_contract_support::operation_denial;
use super::{
    WorthQueryApplicationOperationInstallationDenial,
    WorthQueryApplicationOperationInstallationDenialKind,
};
use crate::application_schema::WorthQueryInstalledApplicationSchema;
use worth_query_declaration::facade::portable_identity::WorthQueryPortableTypeIdentity;

/// Finds the operation in an installed declaration's canonically sorted members.
pub(super) fn declared_operation_input<'a>(
    members: &'a [ApplicationSchemaMember],
    operation: &str,
) -> Option<&'a WorthQueryPortableTypeIdentity> {
    const OPERATION_VARIANT: ApplicationSchemaMember = ApplicationSchemaMember::Operation {
        operation: String::new(),
        input_type: WorthQueryPortableTypeIdentity::declared(""),
    };
    let index = members
        .binary_search_by(|member| match member {
            ApplicationSchemaMember::Operation {
                operation: candidate,
                ..
            } => candidate.as_str().cmp(operation),
            _ => member.cmp(&OPERATION_VARIANT),
        })
        .ok()?;
    match &members[index] {
        ApplicationSchemaMember::Operation { input_type, .. } => Some(input_type),
        _ => None,
    }
}

/// The exact installed declaration named by a typed operation reference.
///
/// This resolves shared declaration truth only. Executable-contract compilation
/// and capability graph authority are separate downstream consumers.
pub(super) struct ResolvedApplicationOperationDeclaration {
    operation: String,
    input_type: &'static str,
}

impl ResolvedApplicationOperationDeclaration {
    pub(super) fn operation(&self) -> &str {
        &self.operation
    }

    pub(super) const fn input_type(&self) -> &'static str {
        self.input_type
    }
}

pub(super) fn resolve_operation_declaration<Schema, Operation, Input>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    operation: &str,
) -> Result<ResolvedApplicationOperationDeclaration, WorthQueryApplicationOperationInstallationDenial>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
    Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
    Input: 'static,
{
    let input_type = Operation::InputBinding::IDENTITY_NAME;
    if !schema
        .member_provenance
        .admits_operation::<Operation, Input>(operation, &Operation::InputBinding::IDENTITY)
    {
        return Err(operation_denial(
            WorthQueryApplicationOperationInstallationDenialKind::OperationMeaningChanged,
            operation,
        ));
    }
    if !declared_operation_input(schema.installed_declaration().members(), operation)
        .is_some_and(|installed| installed.as_str() == input_type)
    {
        return Err(operation_denial(
            WorthQueryApplicationOperationInstallationDenialKind::OperationNotInstalled,
            operation,
        ));
    }
    Ok(ResolvedApplicationOperationDeclaration {
        operation: operation.to_owned(),
        input_type,
    })
}
