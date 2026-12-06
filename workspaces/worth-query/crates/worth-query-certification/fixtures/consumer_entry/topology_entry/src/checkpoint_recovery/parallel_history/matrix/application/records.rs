//! One record model owns field lowering and reusable scalar bindings.

use crate::checkpoint_recovery::support::scope_authorization::FixtureScopeOwner;
use worth_query_decl::facade::application_schema::{
    fragment::{self, *},
    *,
};

pub struct HistoryRecords;
impl fragment::Fragment for HistoryRecords {
    type Truth = fragment::Branched;
    const NAME: &'static str = "history_records";
    type Bindings = HistoryRecordsBindings;
    type Members = (Node,);
}
pub struct HistoryRecordsBindings;
impl fragment::BindingSet for HistoryRecordsBindings {
    type Work<'a> = ValueDecodeAdmission<'a>;
    fn with_admission<T>(
        work: &mut Self::Work<'_>,
        run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
    ) -> T {
        run(work)
    }
}
impl fragment::Scalar<String> for HistoryRecordsBindings {
    type Binding = StringApplicationValueBinding;

    const WRITABLE: bool = false;
}
impl fragment::Scalar<u64> for HistoryRecordsBindings {
    type Binding = U64ApplicationValueBinding;

    const WRITABLE: bool = true;
}
#[derive(Clone, Copy)]
pub struct Node;
impl fragment::Entity for Node {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Node";
    type Aspects = (NodeFacts,);
    type Relations = (Prerequisite, FixtureScopeOwner);
}
impl Node {
    pub fn reference<Schema: super::SchemaBinding>() -> ApplicationEntityRef<Schema, Self> {
        entity(HistoryRecords, Self)
    }
    pub fn owner<S: super::SchemaBinding>(
    ) -> ApplicationRelationRef<S, FixtureScopeOwner, Self, crate::Principal> {
        relation(HistoryRecords, Self, FixtureScopeOwner)
    }
}
pub struct NodeFacts;
impl fragment::Aspect for NodeFacts {
    const NAME: &'static str = "NodeFacts";
    type Row = NodeFactsValue;
}
impl NodeFacts {
    pub fn reference<Schema: super::SchemaBinding>() -> AspectSelection<HistoryRecords, Node, Self>
    {
        aspect(HistoryRecords, Node, Self)
    }
}
pub struct NodeFactsValue {
    pub node_key: String,
    pub revision: u64,
    pub value: u64,
    pub applied: u64,
}
impl fragment::Record<NodeFactsValue> for HistoryRecordsBindings {
    fn record() -> impl fragment::Shape<NodeFactsValue, Self> {
        fragment::field("NodeKey", |row: &NodeFactsValue| row.node_key.clone())
            .equality_queryable(true)
            .and("Revision", |row: &NodeFactsValue| row.revision)
            .equality_queryable(true)
            .and("Value", |row: &NodeFactsValue| row.value)
            .equality_queryable(true)
            .and("Applied", |row: &NodeFactsValue| row.applied)
            .equality_queryable(true)
            .build(
                |node_key, revision, value, applied, _: &mut ValueDecodeAdmission<'_>| {
                    Ok::<_, std::convert::Infallible>(NodeFactsValue {
                        node_key,
                        revision,
                        value,
                        applied,
                    })
                },
            )
    }
}
pub type NodeKey = FieldSelection<HistoryRecords, Node, NodeFacts, String>;
pub type Revision = FieldSelection<HistoryRecords, Node, NodeFacts, u64>;
pub type Value = FieldSelection<HistoryRecords, Node, NodeFacts, u64>;
pub type Applied = FieldSelection<HistoryRecords, Node, NodeFacts, u64>;

pub struct Prerequisite;
impl fragment::Relation for Prerequisite {
    const NAME: &'static str = "Prerequisite";
    type To = Node;
}
impl Prerequisite {
    pub fn reference<S: super::SchemaBinding>() -> ApplicationRelationRef<S, Self, Node, Node> {
        relation(HistoryRecords, Node, Self)
    }
}
