#[path = "schema/records.rs"]
pub mod storage_model;
use super::*;
pub use storage_model::{
    DispatchModel, ExternalIdentity, GeneratedBy, Key, Mapping, MappingStatus, MappingTarget, Node,
    ParentName, Principal, PrincipalIdentity, Produced, Value, Width,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::fragment::{self, *};
use worth_query_decl::facade::authentication::*;
#[derive(Clone, Copy)]
pub struct Schema;
impl Fragment for Schema {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "Schema";
    type Bindings = NoBindings;
    type Members = (Contribution,);
}
impl ApplicationSchema for Schema {
    const OWNER: &'static str = "worth.query.generic-dependent-dispatch";
    const NAME: &'static str = <Self as Fragment>::NAME;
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

pub struct PrincipalBinding;
impl PrincipalBinding {
    pub fn reference() -> ApplicationPrincipalBindingRef<
        Schema,
        Self,
        Mapping,
        Principal,
        <PrincipalIdentity as RecordSelection>::Value,
        <PrincipalIdentity as RecordSelection>::Binding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "PrincipalBinding",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                    select_field::<_, _, _, <ExternalIdentity as RecordSelection>::Value, _, _>(
                        DispatchModel,
                        Mapping,
                        storage_model::MappingFacts,
                        "ExternalIdentity",
                    ),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    select_field::<_, _, _, <MappingStatus as RecordSelection>::Value, _, _>(
                        DispatchModel,
                        Mapping,
                        storage_model::MappingFacts,
                        "MappingStatus",
                    ),
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(
                    MappingTarget::reference(),
                ),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    select_field::<_, _, _, u64, _, _>(
                        DispatchModel,
                        Principal,
                        storage_model::PrincipalFacts,
                        "PrincipalIdentity",
                    ),
                ),
            },
        )
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let schema = schema
        .principal_binding(PrincipalBinding::reference())
        .application_query(route_query::definition())
        .application_query_binding::<route_query::Binding>()
        .application_query(query::definition())
        .application_query_binding::<ReadBinding>();
    let schema = realization::declare(schema);
    if super::PRIVATE_AGGREGATES {
        aggregate_schema::declare(schema)
    } else {
        schema
    }
}
