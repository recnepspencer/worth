#[path = "schema/records.rs"]
mod storage_model;
pub use storage_model::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::declaration::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility, ApplicationQueryResultFieldRef,
    ApplicationQueryResultShapeBuilder,
};
use worth_query_host::facade::{declaration, primary_graph};
use worth_query_host::facade::{
    worth_query_application_query, worth_query_effect, worth_query_operation, worth_query_operation_emits,
    worth_query_portable_type, worth_query_structured_value_binding,
};

mod authorization;
mod decision_reads;
pub mod integrity;
pub use integrity::TemporalIntegrity;

use worth_query_decl::facade::application_schema::{
    fragment::{self, *},
    *,
};
#[derive(Clone, Copy)]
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
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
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
impl TemporalHostSchema {
    pub fn declaration() -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        <Self as ApplicationSchema>::declaration()
    }
}
impl ApplicationSchemaComposition for TemporalHostSchema {
    type Contributions = <Self as Fragment>::Members;
}

pub struct TemporalHostContribution;
impl ApplicationSchemaContribution<TemporalHostSchema> for TemporalHostContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("temporal_host_courtroom.example.v1");
    type Members = (TemporalModel, Contracts);
}
impl TemporalHostContribution {
    pub const fn reference() -> ApplicationSchemaContributionRef<TemporalHostSchema, Self> {
        ApplicationSchemaContributionRef::from_contribution()
    }
}
pub struct Contracts;
impl Registration<TemporalHostSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        Ok({
            let schema = decision_reads::declare(schema)?;
            let schema = schema
                .principal_binding(TemporalPrincipalBinding::reference())
                .effect(TemporalExecutionEffect::reference())
                .operation(
                    ExecuteTemporal::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .operation(
                    AmendTemporal::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .operation(
                    RevokeTemporalPrincipal::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .operation_projection_work_budget(RevokeTemporalPrincipal::reference(), 3)
                .operation_read_field(
                    RevokeTemporalPrincipal::reference(),
                    select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
                        TemporalModel,
                        ExternalMapping,
                        ExternalIdentity,
                        "MappingStatusField",
                    ),
                )
                .operation_write(
                    RevokeTemporalPrincipal::reference(),
                    select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
                        TemporalModel,
                        ExternalMapping,
                        ExternalIdentity,
                        "MappingStatusField",
                    ),
                )
                .operation_projection_work_budget(ExecuteTemporal::reference(), 16)
                .operation_read_field(
                    ExecuteTemporal::reference(),
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentEffectField",
                    ),
                )
                .operation_write(
                    ExecuteTemporal::reference(),
                    select_field::<_, _, _, u64, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentRevisionField",
                    ),
                )
                .operation_write(
                    ExecuteTemporal::reference(),
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentLifecycleField",
                    ),
                )
                .operation_write(
                    ExecuteTemporal::reference(),
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentEffectField",
                    ),
                )
                .operation_emit(ExecuteTemporal::reference(), TemporalExecutionEffect::reference())
                .operation_projection_work_budget(AmendTemporal::reference(), 12)
                .operation_read_field(
                    AmendTemporal::reference(),
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentGateField",
                    ),
                )
                .operation_read_field(
                    AmendTemporal::reference(),
                    select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentDueField"),
                )
                .operation_read_field(
                    AmendTemporal::reference(),
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentInputField",
                    ),
                )
                .operation_write(
                    AmendTemporal::reference(),
                    select_field::<_, _, _, u64, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentRevisionField",
                    ),
                )
                .operation_write(
                    AmendTemporal::reference(),
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentLifecycleField",
                    ),
                )
                .operation_write(
                    AmendTemporal::reference(),
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentGateField",
                    ),
                )
                .operation_write(
                    AmendTemporal::reference(),
                    select_field::<_, _, _, u64, _, _>(TemporalModel, TemporalIntent, IntentFacts, "IntentDueField"),
                )
                .operation_write(
                    AmendTemporal::reference(),
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentInputField",
                    ),
                )
                .invariant(integrity::definition())
                .application_query(temporal_intent_query_definition());
            super::application_entry::declare(authorization::declare(schema))
        })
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TemporalInput(pub String);
worth_query_portable_type!(TemporalInput => "worth.query.test.host.temporal.input.v1");

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AmendTemporalInput {
    pub identity: String,
    pub revision: u64,
    pub due: u64,
    pub lifecycle: String,
    pub input: String,
    pub gate: String,
}
worth_query_portable_type!(AmendTemporalInput => "worth.query.test.host.temporal.amend_input.v1");

worth_query_structured_value_binding!(pub TemporalInputBinding for TemporalInput { identity: "worth.query.test.host.temporal.input.v1" });
worth_query_operation!(pub ExecuteTemporal for TemporalHostSchema, input TemporalInputBinding;
    writes [IntentRevisionField, IntentLifecycleField]
);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TemporalExecutionNotice {
    pub identity: String,
}
worth_query_portable_type!(TemporalExecutionNotice => "worth.query.test.host.temporal.execution_notice.v1");

worth_query_structured_value_binding!(pub TemporalExecutionNoticeBinding for TemporalExecutionNotice { identity: "worth.query.test.host.temporal.execution_notice.v1" });

worth_query_effect!(pub TemporalExecutionEffect for TemporalHostSchema, payload TemporalExecutionNoticeBinding);
worth_query_operation_emits!(ExecuteTemporal => [TemporalExecutionEffect]);
worth_query_structured_value_binding!(pub AmendTemporalInputBinding for AmendTemporalInput { identity: "worth.query.test.host.temporal.amend_input.v1" });
worth_query_operation!(pub AmendTemporal for TemporalHostSchema, input AmendTemporalInputBinding;
    writes [IntentRevisionField, IntentLifecycleField]
);

worth_query_operation!(pub RevokeTemporalPrincipal for TemporalHostSchema, input TemporalInputBinding);

#[path = "schema/query.rs"]
mod query;
pub use query::*;
