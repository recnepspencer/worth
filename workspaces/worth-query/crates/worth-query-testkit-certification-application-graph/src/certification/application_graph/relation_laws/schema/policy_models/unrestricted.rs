//! One relation law model.
use super::super::*;
pub struct UnrestrictedRecords;
impl Fragment for UnrestrictedRecords {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "graph_records";
    type Bindings = GraphBindings;
    type Members = (ExternalMapping, Principal, Leaf, Node);
}

impl GraphModel for UnrestrictedRecords {
    type Node = Node;
    type Precedes = Precedes;
    type Feeds = Feeds;
    type Key = FieldSelection<Self, Node, NodeFacts, u64>;
    type Weight = RelationFieldSelection<Self, Node, Precedes, EdgeFacts, u64>;
    fn node_key() -> Self::Key {
        worth_query_decl::facade::application_schema::fragment::select_field(
            Self, Node, NodeFacts, "NodeKey",
        )
    }
    fn edge_weight() -> Option<Self::Weight> {
        None
    }
}
