//! A real field-valued grant controls each resource facet independently of Close.
pub use super::super::{grants, host::Host, schema::*};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::{
    application_capability::*, application_schema::*, worth_query_capability,
    worth_query_operation, worth_query_operation_reads, worth_query_structured_value_binding,
};
pub use worth_query_host::facade::{admission::authenticated_principal::*, primary_graph::*};

worth_query_capability!(pub ResourceDisclosure in CapabilitySchema);
#[derive(Clone, serde::Serialize)]
pub struct MetadataInput {
    pub identity: String,
}
worth_query_structured_value_binding!(pub MetadataInputBinding for MetadataInput { identity: "capability-retention.resource-metadata-input.v1" });
worth_query_operation!(pub InspectResource for CapabilitySchema, input MetadataInputBinding);

impl ApplicationCapabilityRequest<CapabilitySchema, ResourceDisclosure> for MetadataInput {
    type Scope = Document;
    type Context = grants::GrantContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<CapabilitySchema, Document, grants::GrantContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        Ok(grants::projection(1, &self.identity).field(
            ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(1).unwrap(),
        ))
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<CapabilitySchema>,
) -> ApplicationSchemaDeclarationBuilder<CapabilitySchema> {
    schema
        .operation(
            InspectResource::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(InspectResource::reference(), 32)
        .operation_read_field(
            InspectResource::reference(),
            select_field::<_, _, _, String, _, _>(
                CapabilityModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
        )
        .capability(grants::grant_contract_for_field(
            ResourceDisclosure::reference(),
            InspectResource::reference(),
            1,
            1,
            ApplicationCapabilityRecordedActorRule::not_applicable(),
            ApplicationCapabilityFieldDimension::bound(select_field::<_, _, _, u64, _, _>(
                CapabilityModel,
                super::super::host::Grant,
                super::super::host::GrantFacts,
                "ResourceDisclosureField",
            ))
            .unwrap(),
            ApplicationCapabilityDisclosureRule::permit([
                ApplicationCapabilityScopeGuard::requiring([
                    ApplicationCapabilityAcceptedValues::one_of(
                        select_field::<_, _, _, u64, _, _>(
                            CapabilityModel,
                            super::super::host::Grant,
                            super::super::host::GrantFacts,
                            "ResourceDisclosureField",
                        ),
                        [
                            ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(1)
                                .unwrap(),
                        ],
                    )
                    .unwrap(),
                ]),
            ]),
        ))
}

pub type Admitted = WorthQueryAdmittedApplicationCapabilityAccess<
    CapabilitySchema,
    ResourceDisclosure,
    InspectResource,
    MetadataInput,
>;

pub fn admit(
    host: &Host,
    actor: &WorthQueryAuthenticatedExternalPrincipal<CapabilitySchema>,
    scope: &WorthQueryRequestScope,
) -> Result<Admitted, WorthQueryOperationAuthorizationDenial> {
    admit_on(
        host,
        actor,
        scope,
        host.application.runtime().current_world(),
    )
}

pub fn admit_on(
    host: &Host,
    actor: &WorthQueryAuthenticatedExternalPrincipal<CapabilitySchema>,
    scope: &WorthQueryRequestScope,
    branch: worth_query_host::facade::product::WorthQueryProductBranch,
) -> Result<Admitted, WorthQueryOperationAuthorizationDenial> {
    host.application
        .runtime()
        .with_application_advancement(scope, |phase| {
            let selected = host
                .application
                .runtime()
                .on_branch(branch)
                .select(&phase)
                .unwrap();
            let installed = host.application.installed_schema();
            let principal = selected
                .resolve_authenticated_principal(
                    &phase,
                    &installed
                        .principal_binding(DocumentPrincipalBinding::reference())
                        .unwrap(),
                    actor,
                    scope,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            selected.admit_capability_access(
                &phase,
                &principal,
                &installed
                    .capability(
                        ResourceDisclosure::reference(),
                        InspectResource::reference(),
                    )
                    .unwrap(),
                MetadataInput {
                    identity: DOCUMENT_IDENTITY.to_owned(),
                },
                scope,
            )
        })
        .unwrap()
}

pub use crate::facade::certification::application_graph::source_only::capability::schema::storage_model::{ResourceDisclosureField};
