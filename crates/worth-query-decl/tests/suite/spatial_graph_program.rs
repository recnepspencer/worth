//! A spatial graph: regions owning nodes placed in 3-D, a partitioned relation
//! that closes every node into a cycle, a symmetric adjacency, interval
//! spans, counters, import labels and a per-region capacity rule.

use worth_query_decl::lowering::{
    ChangedKey, RowOrder, SortDirection, WorthEntity, WorthIndex, WorthInvariant, WorthQuery,
    WorthRelation, WorthRow,
};
use worth_query_decl::{
    lowering::DeleteRule, lowering::GraphLaw, lowering::IndexKind, lowering::MergeLaw,
    worth_program, BranchAuthorization, CanonicalF64, Counter, ProgramDecl, RebacPolicy, Scope,
    ScopeRows, SpatialBox, Violation, WorthEntity, WorthIndex, WorthQuery,
};

#[derive(WorthEntity)]
#[worth(name = "graph.region")]
pub struct Region {
    pub name: u64,
    pub bounds: SpatialBox<3>,
    pub visits: Counter,
}

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "graph.node", owned_by = Region, key = slot)]
pub struct Node {
    pub slot: u32,
    pub position: SpatialBox<3>,
    pub weight: CanonicalF64,
    pub label: Option<u64>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "graph.next", from = Node, to = Node, same_partition, on_delete = cascade)]
pub struct Next;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "graph.adjacent", from = Node, to = Node, symmetric, no_self_edge, unique_edge, min_reachability = 1, max_in = 6)]
pub struct Adjacent {
    pub cost: CanonicalF64,
}

#[derive(WorthEntity)]
#[worth(name = "graph.span")]
pub struct Span {
    pub start: i64,
    pub end: i64,
}

#[derive(WorthIndex)]
#[worth(name = "graph.node_grid", on = Node, spatial(position))]
pub struct NodeGrid;

#[derive(WorthIndex)]
#[worth(name = "graph.spans", on = Span, interval(start, end))]
pub struct Spans;

#[derive(WorthQuery)]
#[worth(name = "graph.wide_spans", from = Span, public, filter = "end - start > 10", order_by(start = desc, end))]
pub struct WideSpans {
    #[worth(on = start, cmp = ">")]
    pub after: i64,
}

/// A region holds at most four nodes.
pub struct RegionCapacity;

impl ::worth_query_decl::__macro::WorthDeclaration for RegionCapacity {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for RegionCapacity {
    const NAME: &'static str = "graph.region_capacity";
    type Entity = Node;

    fn prepare_scope(changed: ChangedKey<'_, Node>) -> Scope<Node> {
        Scope::children_of(changed.parent())
    }

    fn check(_: &Scope<Node>, rows: ScopeRows<'_, Node>) -> Result<(), Violation> {
        if rows.len() > 4 {
            return Err(Violation::new(format!(
                "{} nodes exceed the region's capacity of 4",
                rows.len()
            )));
        }
        Ok(())
    }
}

worth_program! {
    pub struct SpatialGraph;
    name: "graph.core",





    declare: [RegionCapacity, NodeGrid, Spans, Region, Node, Span, WideSpans, Next, Adjacent],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn spatial_graph_program_assembles_with_partition_and_symmetric_laws() {
    let program = ProgramDecl::of::<SpatialGraph>().expect("the graph assembles");
    assert_eq!(
        program
            .parts()
            .rules
            .iter()
            .map(|rule| (rule.name(), rule.entity()))
            .collect::<Vec<_>>(),
        [("graph.region_capacity", "graph.node")]
    );
    assert_eq!(program.relations(), &[Adjacent::RELATION, Next::RELATION]);
    let next = Next::RELATION;
    assert!(next.has(GraphLaw::SamePartition));
    assert!(next.has(GraphLaw::OnDelete(DeleteRule::Cascade)));
    // No delete rule declared: deleting an endpoint is blocked.
    assert!(!Adjacent::RELATION
        .graph_laws()
        .iter()
        .any(|law| matches!(law, GraphLaw::OnDelete(_))));
    assert!(Adjacent::RELATION.has(GraphLaw::MinReachability(1)));
    let bounded = GraphLaw::Cardinality {
        max_out: None,
        max_in: Some(6),
    };
    assert!(Adjacent::RELATION.has(bounded));
    assert!(program
        .schema("graph.next")
        .is_some_and(|schema| schema.fields().is_empty()));
}

#[test]
fn spatial_graph_relation_laws_match_by_payload_not_family() {
    assert!(!Next::RELATION.has(GraphLaw::OnDelete(DeleteRule::Block)));
    assert!(!Adjacent::RELATION.has(GraphLaw::OnDelete(DeleteRule::Cascade)));
    assert!(!Adjacent::RELATION.has(GraphLaw::MinReachability(2)));
    let looser = GraphLaw::Cardinality {
        max_out: None,
        max_in: Some(7),
    };
    assert!(!Adjacent::RELATION.has(looser));
}

#[test]
fn spatial_graph_fields_keep_their_merge_law_and_typed_handles() {
    assert_eq!(Region::FIELDS[2].shape().merge(), MergeLaw::DeltaSum);
    assert_eq!(Region::FIELDS[0].shape().merge(), MergeLaw::ThreeWay);
    assert_eq!(
        Node::FIELDS[Node::POSITION.index()]
            .shape()
            .spatial_dimensions(),
        Some(3)
    );
    assert_eq!((Node::WEIGHT.index(), Node::WEIGHT.name()), (2, "weight"));
    assert_eq!(Node::LABEL.id().row(), "graph.node");
    assert!(matches!(
        NodeGrid::INDEX.kind(),
        IndexKind::Spatial {
            field: 1,
            partition: None
        }
    ));
    assert!(matches!(
        Spans::INDEX.kind(),
        IndexKind::Interval { start: 0, end: 1 }
    ));
    assert_eq!(WideSpans::QUERY.row_limit(), None);
    assert_ne!(Node::ENTITY.table(), Region::ENTITY.table());
}

#[test]
fn spatial_graph_rows_round_trip_through_their_slots() {
    let node = Node {
        slot: 7,
        position: SpatialBox::new([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).expect("finite box"),
        weight: CanonicalF64::from_f64(0.5).expect("finite fixture"),
        label: None,
    };
    let slots = node.clone().into_slots().expect("a node writes");
    assert_eq!(slots.len(), 4);
    assert!(slots[3].is_none());
    assert_eq!(Node::from_slots(&slots).expect("a node reads"), node);
    assert!(Node::from_slots(&slots[..3]).is_err());
    let order = RowOrder::new()
        .then_by(0, SortDirection::Descending)
        .then_by(1, SortDirection::Ascending);
    assert_eq!(WideSpans::QUERY.row_order(), order);
}

#[test]
fn duplicate_index_and_relation_names_are_refused_before_lowering() {
    use worth_query_decl::{Error, WorthProgram};
    for (parts, expected) in [
        (
            SpatialGraph::PARTS.indexes(&[NodeGrid::INDEX, NodeGrid::INDEX]),
            "graph.node_grid",
        ),
        (
            SpatialGraph::PARTS.relations(&[Next::RELATION, Next::RELATION]),
            "graph.next",
        ),
    ] {
        assert!(matches!(ProgramDecl::assemble("graph.core", 1, &parts),
            Err(Error::DuplicateName { name }) if name == expected));
    }
}
