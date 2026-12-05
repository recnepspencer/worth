//! The stockroom's dependency and owned-component relations.
use super::*;

#[derive(WorthQueryRelation)]
#[worth_query(to = Item, from = Item, reference(StockSchema, Records), acyclic,
    deletion = ApplicationRelationDeletionPolicy::CascadeDeleteRelations)]
pub struct DependsOn;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ComponentFacts),
    relations(OwnedBy),
    reference(StockSchema, Records)
)]
pub struct Component;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ComponentFacts, fragment = Records, entity = Component)]
pub struct ComponentRow {
    #[worth_query(equality, unique, read_only)]
    pub component_key: String,
    pub title: String,
}

#[derive(WorthQueryRelation)]
#[worth_query(to = Item, from = Component, reference(StockSchema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target(),
    owned(key = ComponentRow::COL.component_key, cascade_delete = true))]
pub struct OwnedBy;

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = StockSchema, root = Component, namespace = STOCK, member)]
pub struct ComponentView {
    #[worth_query(field = ComponentRow::COL.title)]
    pub title: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    result = ComponentView, public = true, root = Component, scope = ComponentRow::COL.component_key, limits = 1,
)]
pub struct ReadComponent {
    #[worth_query(scope)]
    pub component_key: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = DependencyFacts)]
pub struct DependencyRow {
    pub weight: u64,
}

type DependencyWeight = RelationFieldSelection<Records, Item, DependsOn, DependencyFacts, u64>;
impl OperationWrites<EditStockOp> for DependencyWeight {}

pub fn dependency_weight() -> DependencyWeight {
    select_relation_field(Records, Item, DependsOn, DependencyFacts, "Weight")
}

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Owner, reference(StockSchema, Records))]
pub struct GovernsFor;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    result = ItemView, public = true, root = Item, scope = ItemRow::COL.sku, root_path(DependsOn), limits = 16,
)]
pub struct ReadDependencies {
    #[worth_query(scope)]
    pub sku: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    result = ItemView, public = true, root = Item, scope = ComponentRow::COL.component_key,
    root_path(OwnedBy), limits = 1,
)]
pub struct ReadComponentOwner {
    #[worth_query(scope)]
    pub component_key: String,
}
