//! Outgoing discovery reads the actual generated membership at the applied pin.
use super::super::*;

#[derive(Clone, Debug)]
pub struct ReadChildren(pub String);
#[derive(Clone, Debug)]
pub struct Children(pub Vec<String>);
#[derive(Clone, Debug)]
pub struct ChildKey(String);

worth_query_structured_value_binding!(pub Input for ReadChildren { identity: "dispatch.children.input" });
worth_query_structured_value_binding!(pub ResultBinding for Children { identity: "dispatch.children.rows" });
worth_query_structured_value_binding!(pub KeyBinding for ChildKey { identity: "dispatch.children.key" });
worth_query_application_query!(pub ChildrenQuery for Schema, identity "DispatchChildren", parameters Parameters, result ResultBinding, scope Node => "Node", name "dispatch_children");

pub struct ChildrenSlot;
pub struct KeySlot;
worth_query_portable_type!(ChildrenSlot => "dispatch.children.relation");
worth_query_portable_type!(KeySlot => "dispatch.children.key-field");

fn children() -> ApplicationQueryResultRelationRef<
    ChildrenQuery,
    ChildrenSlot,
    Schema,
    GeneratedBy,
    Node,
    Node,
    ReverseResultTraversal,
    ManyResults,
> {
    ApplicationQueryResultRelationRef::reverse_many("children", GeneratedBy::reference())
}

fn key() -> ApplicationQueryResultFieldRef<ChildrenQuery, KeySlot, Schema, Key> {
    ApplicationQueryResultFieldRef::new("key", storage_model::select_key())
}

impl WorthQueryApplicationProjection<Schema, ChildrenQuery> for Children {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, Schema, ChildrenQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        children()
            .project_all(row)
            .map(|keys: Vec<ChildKey>| Self(keys.into_iter().map(|key| key.0).collect()))
    }
}

impl WorthQueryApplicationProjection<Schema, ChildrenQuery> for ChildKey {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, Schema, ChildrenQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        row.field(key()).map(Self)
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let child_shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        ChildrenQuery,
        Node,
        ChildKey,
        KeyBinding,
    >::new(Node::reference())
    .field(key());
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        ChildrenQuery,
        Node,
        Children,
        ResultBinding,
    >::new(Node::reference())
    .relation(children(), child_shape)
    .build();
    schema
        .application_query(
            ApplicationQueryDefinitionBuilder::declare(ChildrenQuery::reference())
                .root(Node::reference())
                .scope(Node::reference())
                .result_shape(shape)
                .cardinality(ApplicationQueryCardinality::ExactlyOne)
                .disclosure(ApplicationQueryDisclosureContract::public())
                .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
                .lanes(ApplicationQueryLaneEligibility::one_shot())
                .public(),
        )
        .application_query_binding::<Binding>()
}

fn scope(read: ReadChildren) -> String {
    read.0
}

worth_query_query_binding!(pub Binding for ReadChildren, schema Schema, identity "dispatch.children.read", input Input,
    query ChildrenQuery, parameters Parameters => |_| ApplicationQueryParameterSet::new(), result ResultBinding,
    principal PrincipalBinding, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key, field storage_model::select_key(), value scope, limits results 1);
