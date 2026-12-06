//! One relation law model.
use super::super::*;
pub struct CustomDerivedOwnerRecords;
impl Fragment for CustomDerivedOwnerRecords {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "graph_records";
    type Bindings = GraphBindings;
    type Members = (ExternalMapping, Principal, Leaf, CustomDerivedOwnerNode);
}
pub struct CustomDerivedOwnerNode;
impl Entity for CustomDerivedOwnerNode {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = <Node as Entity>::NAME;
    type Aspects = <Node as Entity>::Aspects;
    type Relations = (CustomDerivedOwnerPrecedes, CustomDerivedOwnerFeeds);
}
pub struct CustomDerivedOwnerPrecedes;
impl Relation for CustomDerivedOwnerPrecedes {
    const NAME: &'static str = <Precedes as Relation>::NAME;
    type To = CustomDerivedOwnerNode;
    const SELF_EDGES: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY
            .endpoints
            .self_edges_allowed;
    const CARDINALITY: ApplicationRelationCardinality =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY.cardinality;
    const DELETION: ApplicationRelationDeletionPolicy =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY.deletion;
    const CROSS_CONTEXT: ApplicationRelationCrossContextPolicy =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY
            .endpoints
            .cross_context_policy;
    const ACYCLIC: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY.acyclic;
    const SYMMETRIC: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY.symmetric;
    const ORBIT: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY.orbit;
    const UNIQUE: Option<ApplicationRelationUniquenessScope> =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY.unique;
    const SAME_PARTITION_ENDPOINTS: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY
            .same_partition_endpoints;
    const REACHES_AT_LEAST: Option<ApplicationRelationMinimumReachability> =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::INTEGRITY.reaches_at_least;
}
pub struct CustomDerivedOwnerFeeds;
impl Relation for CustomDerivedOwnerFeeds {
    const NAME: &'static str = <Feeds as Relation>::NAME;
    type To = Leaf;
    const SELF_EDGES: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY
            .endpoints
            .self_edges_allowed;
    const CARDINALITY: ApplicationRelationCardinality =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY
            .cardinality;
    const DELETION: ApplicationRelationDeletionPolicy =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY.deletion;
    const CROSS_CONTEXT: ApplicationRelationCrossContextPolicy =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY
            .endpoints
            .cross_context_policy;
    const ACYCLIC: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY.acyclic;
    const SYMMETRIC: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY.symmetric;
    const ORBIT: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY.orbit;
    const UNIQUE: Option<ApplicationRelationUniquenessScope> =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY.unique;
    const SAME_PARTITION_ENDPOINTS: bool =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY
            .same_partition_endpoints;
    const REACHES_AT_LEAST: Option<ApplicationRelationMinimumReachability> =
        <super::super::super::derived::CustomDerivedOwner as LawPolicy>::FEEDS_INTEGRITY
            .reaches_at_least;
}

impl GraphModel for CustomDerivedOwnerRecords {
    type Node = CustomDerivedOwnerNode;
    type Precedes = CustomDerivedOwnerPrecedes;
    type Feeds = CustomDerivedOwnerFeeds;
    type Key = FieldSelection<Self, CustomDerivedOwnerNode, NodeFacts, u64>;
    type Weight = RelationFieldSelection<
        Self,
        CustomDerivedOwnerNode,
        CustomDerivedOwnerPrecedes,
        EdgeFacts,
        u64,
    >;
    fn node_key() -> Self::Key {
        worth_query_decl::facade::application_schema::fragment::select_field(
            Self,
            CustomDerivedOwnerNode,
            NodeFacts,
            "NodeKey",
        )
    }
    fn edge_weight() -> Option<Self::Weight> {
        None
    }
}
impl OperationCreates<super::super::super::creation::CreateNode> for CustomDerivedOwnerNode {}
impl OperationReads<super::super::super::feeding::EditFeeds> for CustomDerivedOwnerNode {}
impl OperationDeletes<super::super::super::feeding::EditFeeds> for CustomDerivedOwnerNode {}
impl OperationReads<super::super::super::operation::EditEdges> for CustomDerivedOwnerPrecedes {}
impl OperationLinks<super::super::super::operation::EditEdges> for CustomDerivedOwnerPrecedes {}
impl OperationUnlinks<super::super::super::operation::EditEdges> for CustomDerivedOwnerPrecedes {}
impl OperationLinks<super::super::super::creation::CreateNode> for CustomDerivedOwnerPrecedes {}
impl OperationReads<super::super::super::feeding::EditFeeds> for CustomDerivedOwnerFeeds {}
impl OperationLinks<super::super::super::feeding::EditFeeds> for CustomDerivedOwnerFeeds {}
impl OperationUnlinks<super::super::super::feeding::EditFeeds> for CustomDerivedOwnerFeeds {}
