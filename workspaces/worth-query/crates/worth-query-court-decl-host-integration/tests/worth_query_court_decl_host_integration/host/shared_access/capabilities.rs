//! WORTH capability contracts (`ReadProjectCapability` and `WatchProjectCapability`).

use super::schema::{
    ExternalIdentityAspect, PrincipalIdentityAspect, ProjectGrantAspect, ProjectStateAspect, SharedModel,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_capability::*,
    application_schema::{
        fragment::{RecordSelection, Registration},
        *,
    },
    worth_query_capability, worth_query_capability_context, worth_query_capability_provenance, worth_query_operation,
    worth_query_operation_reads, worth_query_structured_value_binding,
};

use worth_query_host::facade::shared_access::{
    scope_grant_value, ScopeAccess, ScopeGrantAction, ScopeGrantDisclosure, ScopeGrantDisclosureBinding,
    ScopeGrantPurpose,
};

use super::schema::{
    ExternalIdentityField, ExternalMapping, GrantModeField, GrantParent, GrantResource, Grantee, Grantor,
    MappingStatusField, MappingTarget, Principal, Project, ProjectGrant, ProjectKeyField, ProjectVersionField,
    SharedProjectSchema,
};

pub struct SharedPrincipalBinding;
impl SharedPrincipalBinding {
    pub fn reference() -> ApplicationPrincipalBindingRef<
        SharedProjectSchema,
        Self,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "SharedPrincipalBinding",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(select_field::<
                    _,
                    _,
                    _,
                    <ExternalIdentityField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    SharedModel,
                    ExternalMapping,
                    ExternalIdentityAspect,
                    "ExternalIdentityField",
                )),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(select_field::<
                    _,
                    _,
                    _,
                    <MappingStatusField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    SharedModel,
                    ExternalMapping,
                    ExternalIdentityAspect,
                    "MappingStatusField",
                )),
                target: ApplicationPrincipalTargetRequirement::from_relation(MappingTarget::reference()),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(select_field::<
                    _,
                    _,
                    _,
                    u64,
                    _,
                    _,
                >(
                    SharedModel,
                    Principal,
                    PrincipalIdentityAspect,
                    "PrincipalIdField",
                )),
            },
        )
    }
}

impl Registration<SharedProjectSchema> for SharedPrincipalBinding {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SharedProjectSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(builder.principal_binding(Self::reference()))
    }
}

worth_query_capability_context!(pub SharedAccessContext in SharedProjectSchema);
worth_query_capability_provenance!(pub SharedAccessProvenance in SharedProjectSchema);
worth_query_capability!(pub ReadProjectCapability in SharedProjectSchema);
worth_query_capability!(pub WatchProjectCapability in SharedProjectSchema);
worth_query_structured_value_binding!(pub ProjectCapabilityInputBinding for String {
    identity: "worth.query.court.shared_access.cap_input.v1"
});
worth_query_operation!(pub ReadProjectOperation for SharedProjectSchema, input ProjectCapabilityInputBinding);
worth_query_operation!(pub WatchProjectOperation for SharedProjectSchema, input ProjectCapabilityInputBinding);
worth_query_operation_reads!(ReadProjectOperation => [ProjectKeyField, ProjectVersionField]);
worth_query_operation_reads!(WatchProjectOperation => [ProjectKeyField, ProjectVersionField]);

pub fn text(value: &str) -> ApplicationEncodedScalarValue<StringApplicationValueBinding> {
    ApplicationEncodedScalarValue::try_new(value.to_owned()).unwrap()
}

/// The disclosure value a read grant carries.
pub fn scope_view() -> ApplicationEncodedScalarValue<ScopeGrantDisclosureBinding> {
    scope_grant_value(ScopeGrantDisclosure::ScopeView)
}

fn project_capability_request<Dimension: ApplicationScalarValueBinding>(
    project_key: &str,
    dimension: ApplicationEncodedScalarValue<Dimension>,
) -> Result<
    ApplicationCapabilityRequestProjection<SharedProjectSchema, Project, SharedAccessContext>,
    ApplicationCapabilityRequestProjectionDenial,
> {
    Ok(ApplicationCapabilityRequestProjection::new(
        ApplicationCapabilityEntitySelector::new(
            select_field::<_, _, _, String, _, _>(SharedModel, Project, ProjectStateAspect, "ProjectKey"),
            text(project_key),
        )
        .unwrap(),
        scope_grant_value(ScopeGrantAction::Access),
        scope_grant_value(ScopeGrantPurpose::Shared),
        ApplicationCapabilityRequestContext::new(SharedAccessContext::reference()),
    )
    .field(dimension))
}

impl ApplicationCapabilityRequest<SharedProjectSchema, ReadProjectCapability> for String {
    type Scope = Project;
    type Context = SharedAccessContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<SharedProjectSchema, Project, SharedAccessContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        project_capability_request(self, scope_view())
    }
}

impl ApplicationCapabilityRequest<SharedProjectSchema, WatchProjectCapability> for String {
    type Scope = Project;
    type Context = SharedAccessContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<SharedProjectSchema, Project, SharedAccessContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        project_capability_request(self, scope_grant_value(ScopeAccess::ReadAndWatch))
    }
}

impl Registration<SharedProjectSchema> for SharedAccessContext {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SharedProjectSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(schema.capability_context(Self::reference()))
    }
}

impl Registration<SharedProjectSchema> for SharedAccessProvenance {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SharedProjectSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(schema.capability_provenance(Self::reference()))
    }
}

impl Registration<SharedProjectSchema> for ReadProjectOperation {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SharedProjectSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(schema
            .operation(
                Self::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(Self::reference(), 64)
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(SharedModel, Project, ProjectStateAspect, "ProjectKey"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(SharedModel, Project, ProjectStateAspect, "ProjectVersion"),
            ))
    }
}

impl Registration<SharedProjectSchema> for WatchProjectOperation {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SharedProjectSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(schema
            .operation(
                Self::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(Self::reference(), 64)
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(SharedModel, Project, ProjectStateAspect, "ProjectKey"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(SharedModel, Project, ProjectStateAspect, "ProjectVersion"),
            ))
    }
}

impl Registration<SharedProjectSchema> for ReadProjectCapability {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SharedProjectSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(schema.capability(build_capability_contract(
            ReadProjectCapability::reference(),
            ReadProjectOperation::reference(),
            select_field::<_, _, _, ScopeGrantDisclosure, _, _>(
                SharedModel,
                ProjectGrant,
                ProjectGrantAspect,
                "GrantDisclosure",
            ),
            vec![scope_view()],
        )))
    }
}

impl Registration<SharedProjectSchema> for WatchProjectCapability {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SharedProjectSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(schema.capability(build_capability_contract(
            WatchProjectCapability::reference(),
            WatchProjectOperation::reference(),
            select_field::<_, _, _, <GrantModeField as RecordSelection>::Value, _, _>(
                SharedModel,
                ProjectGrant,
                ProjectGrantAspect,
                "GrantMode",
            ),
            vec![scope_grant_value(ScopeAccess::ReadAndWatch)],
        )))
    }
}

mod contract;
pub(super) use contract::build_capability_contract;
