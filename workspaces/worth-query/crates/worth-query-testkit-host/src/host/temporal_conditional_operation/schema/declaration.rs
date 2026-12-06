//! Tuple composition and the existing temporal operation contracts.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::{
    fragment::{self, *},
    *,
};

#[path = "authorization.rs"]
mod authorization;

pub struct TemporalHostSchema;
impl Fragment for TemporalHostSchema {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "TemporalHostSchema";
    type Bindings = NoBindings;
    type Members = (TemporalHostContribution,);
}
impl ApplicationSchema for TemporalHostSchema {
    const OWNER: &'static str = "temporal_host_courtroom";
    const NAME: &'static str = <Self as Fragment>::NAME;
    fn declaration() -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        fragment::declare(Self)
    }
    fn visit_compensating_action<
        V: worth_query_decl::facade::application_aftermath::ApplicationCorrectionVisitor<Self>,
    >(
        source: std::any::TypeId,
        visitor: V,
    ) -> V::Output {
        fragment::visit_compensating_action(Self, source, visitor)
    }
}
impl ApplicationSchemaComposition for TemporalHostSchema {
    type Contributions = <Self as Fragment>::Members;
}
impl TemporalHostSchema {
    pub fn declaration() -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        <Self as ApplicationSchema>::declaration()
    }
}
pub struct TemporalHostContribution;
impl ApplicationSchemaContribution<TemporalHostSchema> for TemporalHostContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("worth.query.host.courtroom.temporal.v1");
    type Members = (
        TemporalModel,
        TemporalPrincipalBinding,
        TemporalAmendmentEffect,
        TemporalExecutionEffect,
        (
            ExecuteTemporal,
            AmendTemporal,
            AmendTemporalAndPublishDefinition,
            RevokeTemporalPrincipal,
            crate::facade::host::temporal_conditional_operation::writeback_grant::WritebackAccess,
        ),
        (
            TemporalIntentQuery,
            TemporalIntentCurrentReadBinding,
            TemporalIntentTargetsQuery,
            TemporalIntentTargetsReadBinding,
            TemporalIntentLiveQuery,
        ),
        authorization::TemporalOperationAuthorization,
    );
}
impl TemporalHostContribution {
    pub const fn reference() -> ApplicationSchemaContributionRef<TemporalHostSchema, Self> {
        ApplicationSchemaContributionRef::from_contribution()
    }
}
pub struct TemporalPrincipalBinding;
impl TemporalPrincipalBinding {
    pub fn reference() -> ApplicationPrincipalBindingRef<
        TemporalHostSchema,
        Self,
        ExternalMapping,
        Principal,
        <PrincipalIdentityField as RecordSelection>::Value,
        <PrincipalIdentityField as RecordSelection>::Binding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "TemporalPrincipalBinding",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(select_field::<
                    _,
                    _,
                    _,
                    <ExternalIdentityField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    TemporalModel,
                    ExternalMapping,
                    ExternalIdentity,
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
                    TemporalModel,
                    ExternalMapping,
                    ExternalIdentity,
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
                    TemporalModel,
                    Principal,
                    PrincipalFacts,
                    "PrincipalIdentityField",
                )),
            },
        )
    }
}
impl Registration<TemporalHostSchema> for TemporalPrincipalBinding {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(builder.principal_binding(Self::reference()))
    }
}
impl Registration<TemporalHostSchema> for TemporalIntentQuery {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(builder.application_query(temporal_intent_query_definition()))
    }
}
impl Registration<TemporalHostSchema> for TemporalIntentCurrentReadBinding {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(builder.application_query_binding::<Self>())
    }
}
impl Registration<TemporalHostSchema> for TemporalIntentTargetsQuery {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(builder.application_query(temporal_intent_targets_query_definition()))
    }
}
impl Registration<TemporalHostSchema> for TemporalIntentTargetsReadBinding {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(builder.application_query_binding::<Self>())
    }
}
impl Registration<TemporalHostSchema> for TemporalIntentLiveQuery {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(builder.application_query(temporal_intent_live_query_definition()))
    }
}
impl Registration<TemporalHostSchema> for ExecuteTemporal {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        let operation = Self::reference();
        Ok(builder
            .operation(operation.definition().no_external_effect().no_aftermath().finish())
            .operation_projection_work_budget(operation, 16)
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentIdentityField",
                ),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentRevisionField"),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentLifecycleField",
                ),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentEffectField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentRevisionField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentLifecycleField",
                ),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentEffectField"),
            )
            .operation_emit(operation, TemporalExecutionEffect::reference()))
    }
}
impl Registration<TemporalHostSchema> for AmendTemporal {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        let operation = Self::reference();
        Ok(builder
            .operation(operation.definition().no_external_effect().no_aftermath().finish())
            .operation_projection_work_budget(operation, SCALED_AMENDMENT_PROJECTION_WORK_BUDGET)
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentRevisionField"),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentLifecycleField",
                ),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentGateField"),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentDueField"),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentInputField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentRevisionField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentLifecycleField",
                ),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentGateField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentDueField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentInputField"),
            ))
    }
}
impl Registration<TemporalHostSchema> for AmendTemporalAndPublishDefinition {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        let operation = Self::reference();
        Ok(builder
            .operation(
                operation
                    .definition()
                    .external_effect(
                        TemporalAmendmentEffect::reference(),
                        WorthQueryExternalEffectCorrelationFamily::new("temporal-amendment").unwrap(),
                    )
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(operation, 12)
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentRevisionField"),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentLifecycleField",
                ),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentGateField"),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentDueField"),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentInputField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentRevisionField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentLifecycleField",
                ),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentGateField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentDueField"),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, String, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentInputField"),
            )
            .operation_emit(operation, TemporalAmendmentEffect::reference()))
    }
}
impl Registration<TemporalHostSchema> for RevokeTemporalPrincipal {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        let operation = Self::reference();
        Ok(builder
            .operation(operation.definition().no_external_effect().no_aftermath().finish())
            .operation_projection_work_budget(operation, 3)
            .operation_read_field(
                operation,
                select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
                    TemporalModel,
                    ExternalMapping,
                    ExternalIdentity,
                    "MappingStatusField",
                ),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
                    TemporalModel,
                    ExternalMapping,
                    ExternalIdentity,
                    "MappingStatusField",
                ),
            ))
    }
}
