//! The incoming connection reads the generating node from a child's scope.
use super::*;

#[path = "generator/children.rs"]
pub mod children;

#[derive(Clone, Debug)]
pub struct ReadGenerator(pub String);
#[derive(Clone, Debug)]
pub struct ChildScope;
#[derive(Clone, Debug)]
pub struct GeneratorKey(pub String);

worth_query_structured_value_binding!(pub Input for ReadGenerator { identity: "dispatch.generator.input" });
worth_query_structured_value_binding!(pub ScopeBinding for ChildScope { identity: "dispatch.generator.child" });
worth_query_structured_value_binding!(pub KeyBinding for GeneratorKey { identity: "dispatch.generator.key" });
worth_query_application_query!(pub GeneratorQuery for Schema, identity "DispatchGenerator", parameters Parameters, result ScopeBinding, scope Node => "Node", name "dispatch_generator");

pub struct GeneratorSlot;
pub struct GeneratorKeySlot;
worth_query_portable_type!(GeneratorSlot => "dispatch.generator.relation");
worth_query_portable_type!(GeneratorKeySlot => "dispatch.generator.key-field");

pub type Selection = ApplicationQueryResultRelationRef<
    GeneratorQuery,
    GeneratorSlot,
    Schema,
    GeneratedBy,
    Node,
    Node,
    ForwardResultTraversal,
    ManyResults,
>;

pub fn generator() -> Selection {
    ApplicationQueryResultRelationRef::forward_many("generator", GeneratedBy::reference())
}

fn key() -> ApplicationQueryResultFieldRef<GeneratorQuery, GeneratorKeySlot, Schema, Key> {
    ApplicationQueryResultFieldRef::new("key", storage_model::select_key())
}

impl WorthQueryApplicationProjection<Schema, GeneratorQuery> for ChildScope {
    fn project(
        _: &WorthQueryApplicationProjectionRow<'_, Schema, GeneratorQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        Ok(Self)
    }
}

impl WorthQueryApplicationProjection<Schema, GeneratorQuery> for GeneratorKey {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, Schema, GeneratorQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        row.field(key()).map(Self)
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let generator_shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        GeneratorQuery,
        Node,
        GeneratorKey,
        KeyBinding,
    >::new(Node::reference())
    .field(key());
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        GeneratorQuery,
        Node,
        ChildScope,
        ScopeBinding,
    >::new(Node::reference())
    .relation(generator(), generator_shape)
    .build();
    let schema = schema
        .application_query(
            ApplicationQueryDefinitionBuilder::declare(GeneratorQuery::reference())
                .root(Node::reference())
                .scope(Node::reference())
                .result_shape(shape)
                .cardinality(ApplicationQueryCardinality::ExactlyOne)
                .disclosure(ApplicationQueryDisclosureContract::public())
                .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
                .lanes(ApplicationQueryLaneEligibility::one_shot())
                .public(),
        )
        .application_query_binding::<Binding>();
    children::declare(schema)
}

fn scope(read: ReadGenerator) -> String {
    read.0
}

worth_query_query_binding!(pub Binding for ReadGenerator, schema Schema, identity "dispatch.generator.read", input Input,
    query GeneratorQuery, parameters Parameters => |_| ApplicationQueryParameterSet::new(), result ScopeBinding,
    principal PrincipalBinding, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key, field storage_model::select_key(), value scope, limits results 1);
