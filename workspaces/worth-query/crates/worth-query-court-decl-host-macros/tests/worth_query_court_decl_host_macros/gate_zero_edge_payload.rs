//! A nested result takes its payload from the edge that produced the row.
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_query::{
        ApplicationHistoryQueryDefinition, ApplicationManagedIndexBinding,
        ApplicationManagedIndexDefinition, ApplicationQueryDisclosureContract,
    },
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, WorthManagedIndex, WorthQuery, WorthQueryAbilities,
    WorthQueryContext, WorthQueryInvariant, WorthQueryRecord, WorthQueryRelation, WorthQueryRow,
    WorthQuerySchema,
};

const EDGE: ApplicationIdentityNamespace = worth_query_identity_namespace!("reference.edge");

#[derive(WorthQuerySchema)]
#[worth_query(schema, owner = "reference.edge", bindings = EdgeBindings, members(Item, Mapping))]
struct Graph;

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(ItemFacts), relations(WithAspects<LinksTo, (EdgeFacts,)>), reference(Graph, Graph))]
struct Item;

#[derive(WorthQueryRelation)]
#[worth_query(to = Item)]
struct LinksTo;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = EdgeBindings, aspect = EdgeFacts)]
struct EdgeRow {
    weight: u64,
}

type Weight = RelationFieldSelection<Graph, Item, LinksTo, EdgeFacts, u64>;

worth_query_native_scalar_bindings!(EdgeBindings);
impl Scalar<WorthQueryExternalPrincipalIdentity> for EdgeBindings {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for EdgeBindings {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(MappingFacts), relations(MapsTo))]
struct Mapping;

#[derive(WorthQueryRelation)]
#[worth_query(to = Item, from = Mapping, reference(Graph, Graph))]
struct MapsTo;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = EdgeBindings, aspect = MappingFacts, fragment = Graph, entity = Mapping, legacy_aliases)]
struct MappingRow {
    #[worth_query(equality)]
    external_id: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = EdgeBindings, aspect = ItemFacts, fragment = Graph, entity = Item, legacy_aliases)]
struct ItemRow {
    #[worth_query(equality, read_only)]
    item_key: u64,
}

worth_query_principal_binding! {
    EdgePrincipal in Graph, mapping Mapping => Item {
        identity: MappingFacts::external_id(),
        status: MappingFacts::status(),
        target: MapsTo,
        principal: ItemKey = ItemFacts::item_key(),
    }
}

#[derive(WorthQueryContext)]
#[worth_query(schema = Graph, principal_binding = EdgePrincipal, mapping = Mapping,
    principal = Item, principal_identity = u64, principal_identity_binding = U64ApplicationValueBinding,
    idempotency_key = u64, idempotency_identity = "reference.edge.idempotency", denial = UnitApplicationValueBinding)]
struct EdgeContext;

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

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Graph, context = EdgeContext, namespace = EDGE, member, root = Item,
    scope = ItemKey, result = ItemView, cardinality = ExactlyOne, limits = 1, audit_history)]
struct ReadItem {
    #[worth_query(scope)]
    key: u64,
}

#[derive(WorthManagedIndex)]
#[worth_query(schema = Graph, entity = Item, source = ReadItemBinding, probe = u64)]
struct ByWeight;

#[derive(WorthQueryInvariant)]
#[worth_query(
    schema = Graph, id = "check_weights", point = CommitBoundary, enforce = BlockCommit,
    provider = "CheckWeightsProvider", groups(RelationIntegrity), cost = ApplicationInvariantCostPosture::Touched,
    reads_typed(entity(Item), column(worth_query_decl::facade::application_schema::fragment::select_relation_field::<_, _, _, _, u64, _, _, _>(Graph, Item, LinksTo, EdgeFacts, "Weight"))), applies = reads,
    observed_rows(index = ByWeight, entity = Item),
)]
struct CheckWeights;

#[derive(WorthQueryInvariant)]
#[worth_query(
    schema = Graph, id = "incomplete_weights", point = CommitBoundary, enforce = BlockCommit,
    provider = "CheckWeightsProvider", groups(RelationIntegrity), cost = ApplicationInvariantCostPosture::Touched,
    reads(ApplicationInvariantScopeTarget::entity::<Item>()), applies = reads,
    observed_rows(index = ByWeight, entity = Item),
)]
struct IncompleteWeights;

fn edge_declaration() -> ApplicationSchemaDeclarationBuilder<Graph> {
    let builder = declaration_builder(Graph)
        .unwrap()
        .principal_binding(EdgePrincipal::reference())
        .query::<ReadItemQuery>()
        .managed_index(ApplicationManagedIndexDefinition::<Graph, ByWeight>::new());
    let history = ApplicationHistoryQueryDefinition::<Graph, ReadItemQueryHistory>::entity(
        Item::reference(),
        ApplicationQueryDisclosureContract::public(),
    )
    .aspect(aspect(Graph, Item, ItemFacts), &builder)
    .unwrap()
    .finish()
    .unwrap();
    builder.application_history_query(history)
}

#[test]
fn observed_rows_refuse_an_invariant_missing_the_edge_audience() {
    let denied = edge_declaration()
        .invariant(IncompleteWeights::definition())
        .build()
        .unwrap_err();
    assert!(matches!(
        denied,
        ApplicationSchemaDeclarationDenial::UnsupportedInvariantSource { invariant, index }
            if invariant == "incomplete_weights" && index == ByWeight::NAME
    ));
}

#[test]
fn edge_payload_keeps_its_relation_owner() {
    let declaration = edge_declaration()
        .invariant(CheckWeights::definition())
        .build()
        .expect("the edge query, history companion, index and invariant share one schema");
    assert!(declaration.erased().members().iter().any(|member| matches!(
        member,
        ApplicationSchemaMember::InvariantManagedIndexSource { invariant, requirement, .. }
            if invariant == "check_weights" && requirement.index() == ByWeight::NAME
    )));
    let selector = LinkedItem::weight::<ReadItemQuery>();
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
