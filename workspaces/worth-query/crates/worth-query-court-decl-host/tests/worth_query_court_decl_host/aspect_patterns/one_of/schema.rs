#[path = "schema/records.rs"]
mod storage_model;
use super::*;
pub use storage_model::Record;
pub use storage_model::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::fragment::{self, *};
#[derive(Clone, Copy)]
pub struct Schema;
impl Fragment for Schema {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "Schema";
    type Bindings = NoBindings;
    type Members = (Contribution,);
}
impl ApplicationSchema for Schema {
    const OWNER: &'static str = "native-record-patterns";
    const NAME: &'static str = <Self as Fragment>::NAME;
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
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
impl Schema {
    pub fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        <Self as ApplicationSchema>::declaration()
    }
}
impl ApplicationSchemaComposition for Schema {
    type Contributions = <Self as Fragment>::Members;
}
pub struct Contribution;
impl ApplicationSchemaContribution<Schema> for Contribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("native-record-patterns.contribution.v1");
    type Members = (
        PatternModel,
        Contracts,
        correction::RegisterEdit,
        sparse::RegisterSparseEdit,
        retired_fields::correction::RegisterRetirement,
        retired_fields::correction::RegisterRestoration,
    );
}

pub struct Contracts;
impl Registration<Schema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(restore_first::declare(retirement::declare(declare(schema)))
            .invariant(rule::definition())
            .application_query(query::definition())
            .application_query_binding::<query::Binding>()
            .application_query(sparse::link_query::definition())
            .application_query_binding::<sparse::link_query::Binding>()
            .application_query_inspection(
                ApplicationQueryInspectionDefinition::<Schema, query::Binding>::new(
                    ApplicationQueryDisclosureContract::public(),
                )
                .unwrap(),
            ))
    }
}

pub struct Actor;
impl Actor {
    pub fn reference() -> ApplicationPrincipalBindingRef<
        Schema,
        Self,
        Mapping,
        Principal,
        <PrincipalId as RecordSelection>::Value,
        <PrincipalId as RecordSelection>::Binding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "Actor",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                    select_field::<_, _, _, <ExternalId as RecordSelection>::Value, _, _>(
                        PatternModel,
                        Mapping,
                        MappingFacts,
                        "ExternalId",
                    ),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                        PatternModel,
                        Mapping,
                        MappingFacts,
                        "Status",
                    ),
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(
                    MappingTarget::reference(),
                ),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    select_field::<_, _, _, u64, _, _>(
                        PatternModel,
                        Principal,
                        PrincipalFacts,
                        "PrincipalId",
                    ),
                ),
            },
        )
    }
}

#[path = "schema/authorization.rs"]
pub(crate) mod authorization;

fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    authorization::declare(schema.principal_binding(Actor::reference()))
}
