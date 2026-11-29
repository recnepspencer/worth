//! A nested result takes its payload from the edge that produced the row.
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{
        fragment::{NativeScalars, RelationFieldSelection, WithAspects},
        ApplicationAbilityVocabulary, ApplicationFieldBindingOwnerKind,
        ApplicationInvariantCostPosture, ApplicationInvariantScopeTarget, ApplicationSchema,
    },
    worth_query_identity_namespace, WorthQueryAbilities, WorthQueryInvariant, WorthQueryRecord,
    WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};

const EDGE: ApplicationIdentityNamespace = worth_query_identity_namespace!("reference.edge");

#[derive(WorthQuerySchema)]
#[worth_query(schema, owner = "reference.edge", bindings = NativeScalars, members(Item))]
struct Graph;

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(), relations(WithAspects<LinksTo, (EdgeFacts,)>))]
struct Item;

#[derive(WorthQueryRelation)]
#[worth_query(to = Item)]
struct LinksTo;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = NativeScalars, aspect = EdgeFacts)]
struct EdgeRow {
    weight: u64,
}

type Weight = RelationFieldSelection<Graph, Item, LinksTo, EdgeFacts, u64>;

#[derive(WorthQueryRow)]
#[worth_query(schema = Graph, root = Item, namespace = EDGE)]
struct LinkedItem {
    #[worth_query(relation_field = Weight)]
    weight: u64,
}

#[derive(WorthQueryRow)]
#[worth_query(schema = Graph, root = Item, namespace = EDGE)]
struct ItemView {
    #[worth_query(relation = LinksTo, nested = LinkedItem)]
    links: Vec<LinkedItem>,
}

#[derive(Copy, Clone, PartialEq, Eq, WorthQueryAbilities)]
#[worth_query(schema = Graph, scoped_to = Item)]
enum GraphRoles<'a, const N: usize>
where
    'a: 'static,
{
    Inspect(core::marker::PhantomData<&'a [(); N]>),
}

struct ByWeight;

#[derive(WorthQueryInvariant)]
#[worth_query(
    schema = Graph, id = "check_weights", point = CommitBoundary, enforce = BlockCommit,
    provider = "reference.edge.check_weights", cost = ApplicationInvariantCostPosture::Touched,
    reads(ApplicationInvariantScopeTarget::Entity("Item".into())), applies = reads,
    observed_rows(index = ByWeight, entity = Item),
)]
struct CheckWeights;

#[test]
fn edge_payload_keeps_its_relation_owner() {
    assert!(Graph::declaration().is_ok());
    let selector = LinkedItem::weight::<()>();
    assert_eq!(selector.field(), "Weight");
    assert_eq!(selector.entity(), "LinksTo");
    assert_eq!(
        selector.source_owner(),
        ApplicationFieldBindingOwnerKind::Relation
    );
    let _ = CheckWeights::observed_source_delta::<core::convert::Infallible>;
    let _ = CheckWeights::definition();
    assert_eq!(GraphRoles::<'static, 2>::ALL[0].ability_name(), "Inspect");
    assert_eq!(
        graph_roles::Inspect::<'static, 2>::reference().scope(),
        "Item"
    );
}
