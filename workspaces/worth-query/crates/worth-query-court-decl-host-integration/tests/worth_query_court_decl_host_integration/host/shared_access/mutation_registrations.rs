//! Schema registrations for the shared-access court's durable operations and mutation bindings.

use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::{
    fragment::Registration, ApplicationSchemaDeclarationBuilder, ApplicationSchemaDeclarationDenial,
};

use super::mutations::{
    GrantProjectAccess, GrantProjectAccessBinding, RevokeProjectAccess, RevokeProjectAccessBinding,
    WriteProjectVersion, WriteProjectVersionBinding,
};
use super::query::ProjectUpdatedEffect;
use super::schema::{
    ExternalIdentityField, GrantActionField, GrantDisclosureField, GrantModeField,
    GrantPurposeField, GrantResource, Grantee, Grantor, MappingStatusField, MappingTarget,
    PrincipalIdField, ProjectGrant, ProjectKeyField, ProjectVersionField, SharedProjectSchema,
};

impl Registration<SharedProjectSchema> for WriteProjectVersion {
    fn register(
        s: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(s.operation(
            Self::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(Self::reference(), 64)
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                super::schema::Project,
                super::schema::ProjectStateAspect,
                "ProjectKey",
            ),
        )
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, u64, _, _>(
                super::schema::SharedModel,
                super::schema::Project,
                super::schema::ProjectStateAspect,
                "ProjectVersion",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, u64, _, _>(
                super::schema::SharedModel,
                super::schema::Project,
                super::schema::ProjectStateAspect,
                "ProjectVersion",
            ),
        )
        .operation_emit(Self::reference(), ProjectUpdatedEffect::reference()))
    }
}

impl Registration<SharedProjectSchema> for WriteProjectVersionBinding {
    fn register(
        s: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(s.application_mutation_binding::<Self>())
    }
}

impl Registration<SharedProjectSchema> for GrantProjectAccess {
    fn register(
        s: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(s.operation(
            Self::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(Self::reference(), 64)
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                super::schema::Project,
                super::schema::ProjectStateAspect,
                "ProjectKey",
            ),
        )
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, u64, _, _>(
                super::schema::SharedModel,
                super::schema::Principal,
                super::schema::PrincipalIdentityAspect,
                "PrincipalIdField",
            ),
        )
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, <ExternalIdentityField as RecordSelection>::Value, _, _>(
                super::schema::SharedModel,
                super::schema::ExternalMapping,
                super::schema::ExternalIdentityAspect,
                "ExternalIdentityField",
            ),
        )
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
                super::schema::SharedModel,
                super::schema::ExternalMapping,
                super::schema::ExternalIdentityAspect,
                "MappingStatusField",
            ),
        )
        .operation_read_relation(Self::reference(), MappingTarget::reference())
        .operation_create(Self::reference(), ProjectGrant::reference())
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantId",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, <GrantActionField as RecordSelection>::Value, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantAction",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, <GrantPurposeField as RecordSelection>::Value, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantPurpose",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, <GrantDisclosureField as RecordSelection>::Value, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantDisclosure",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, <GrantModeField as RecordSelection>::Value, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantMode",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, bool, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantActive",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantWorkflow",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, u64, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantNotBefore",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, u64, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantNotAfter",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, u64, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantDelegationLimit",
            ),
        )
        .operation_link(Self::reference(), Grantor::reference())
        .operation_link(Self::reference(), Grantee::reference())
        .operation_link(Self::reference(), GrantResource::reference()))
    }
}

impl Registration<SharedProjectSchema> for GrantProjectAccessBinding {
    fn register(
        s: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(s.application_mutation_binding::<Self>())
    }
}

impl Registration<SharedProjectSchema> for RevokeProjectAccess {
    fn register(
        s: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(s.operation(
            Self::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(Self::reference(), 64)
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantId",
            ),
        )
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, bool, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantActive",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, bool, _, _>(
                super::schema::SharedModel,
                ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantActive",
            ),
        ))
    }
}

impl Registration<SharedProjectSchema> for RevokeProjectAccessBinding {
    fn register(
        s: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(s.application_mutation_binding::<Self>())
    }
}
