#[path = "schema/records.rs"]
mod storage_model;
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
mod decode_probe;
pub(super) use decode_probe::{refuse_during, DecodeProbeKey};
mod authorization;
pub use storage_model::Record;
pub use storage_model::*;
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
    const OWNER: &'static str = "content-door";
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
        ApplicationSchemaContributionIdentity::new("content-door.contribution.v1");
    type Members = (
        ContentModel,
        Contracts,
        revision::RegisterRevision,
        created_content::RegisterCreation,
    );
}

pub struct Contracts;
impl Registration<Schema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(source::declare(operation::declare(declare(
            authorization::declare(schema),
        ))))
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
                        ContentModel,
                        Mapping,
                        MappingFacts,
                        "ExternalId",
                    ),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    select_field::<_, _, _, <Status as RecordSelection>::Value, _, _>(
                        ContentModel,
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
                        ContentModel,
                        Principal,
                        PrincipalFacts,
                        "PrincipalId",
                    ),
                ),
            },
        )
    }
}

pub fn samples() -> ApplicationContentFieldRef<Values, codec::GridFormat> {
    content_field(
        select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(
            ContentModel,
            Record,
            Samples,
            "Values",
        ),
        codec::GridFormat,
    )
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    schema
        .principal_binding(Actor::reference())
        .invariant(readers::invariant::definition())
}
