use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const GRAPHS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("fresh-relation.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.fresh-relation",
    name = "fresh_relation_dx",
    members(super::program::GraphContribution)
)]
pub struct GraphSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "fresh_relation_dx", bindings = Codecs,
    members(Owner, Mapping, Graph, Node)
)]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(OwnerFacts), reference(GraphSchema, Records))]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(GraphSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(GraphFacts), reference(GraphSchema, Records))]
pub struct Graph;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(NodeFacts),
    relations(NodeOf, Link, Annotation),
    reference(GraphSchema, Records)
)]
pub struct Node;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(GraphSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Graph, from = Node, reference(GraphSchema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target(),
    owned(key = NodeRow::COL.key, cascade_delete = true)
)]
pub struct NodeOf;

#[derive(WorthQueryRelation)]
#[worth_query(from = Node, to = Node, reference(GraphSchema, Records))]
pub struct Link;

#[derive(WorthQueryRelation)]
#[worth_query(from = Node, to = Node, reference(GraphSchema, Records))]
pub struct Annotation;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = GraphFacts, fragment = Records, entity = Graph)]
pub struct GraphRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub left: u64,
    #[worth_query(equality)]
    pub right: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = NodeFacts, fragment = Records, entity = Node)]
pub struct NodeRow {
    #[worth_query(equality, unique, read_only)]
    pub key: u64,
    pub note: u64,
    pub score: u64,
    pub payload: Option<worth_query_decl::facade::BlobField>,
}

pub const REMOVE_BASE_LINK: u64 = 3;
pub const REMOVE_NEW_LINK: u64 = 4;
pub const EDIT_OUTPUT_NOTE: u64 = 9;
pub const CREATE_UNCLAIMED_GRAPH: u64 = 11;
pub const EDIT_PRESERVED_OUTPUT_NOTE: u64 = 12;

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(GRAPHS, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in GraphSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(GRAPHS, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = GraphSchema, root = Graph, namespace = GRAPHS, member)]
pub struct GraphView {
    #[worth_query(field = GraphRow::COL.id)]
    pub id: u64,
    #[worth_query(field = GraphRow::COL.left)]
    pub left: u64,
    #[worth_query(field = GraphRow::COL.right)]
    pub right: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = GraphSchema, context = Desktop, namespace = GRAPHS, member,
    result = GraphView, public = true, root = Graph, scope = GraphRow::COL.id,
    cardinality = ExactlyOne, limits = 8,
)]
pub struct ReadGraph {
    #[worth_query(scope)]
    pub graph: u64,
}
