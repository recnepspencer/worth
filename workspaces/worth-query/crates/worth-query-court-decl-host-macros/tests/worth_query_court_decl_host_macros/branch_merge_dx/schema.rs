//! A stockroom: items with a counted quantity, and the labels they carry.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryAction, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

mod graph_relations;
pub use graph_relations::*;

pub const STOCK: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("branch-merge.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.branch-merge.dx",
    name = "branch_merge_dx",
    members(super::program::StockContribution)
)]
pub struct StockSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "branch_merge_dx",
    bindings = Codecs,
    members(Owner, Mapping, Item, Label, Movement, Component)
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
#[worth_query(
    entity,
    aspects(OwnerFacts),
    relations(GovernsFor),
    reference(StockSchema, Records)
)]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(StockSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ItemFacts),
    relations(Labelled, Restricted, ItemOwner, WithAspects<Pinned, (PinFacts,)>, WithAspects<DependsOn, (DependencyFacts,)>),
    reference(StockSchema, Records)
)]
pub struct Item;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(LabelFacts), reference(StockSchema, Records))]
pub struct Label;

/// One receipt or issue of an item: its stock is the sum of its movements.
#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MovementFacts),
    relations(Moves),
    reference(StockSchema, Records)
)]
pub struct Movement;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(StockSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Item, reference(StockSchema, Records))]
pub struct ItemOwner;

/// The item a movement moves.
#[derive(WorthQueryRelation)]
#[worth_query(
    to = Item, from = Movement, reference(StockSchema, Records),
    deletion = ApplicationRelationDeletionPolicy::CascadeDeleteRelations,
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Moves;

/// A set with tombstones.
#[derive(WorthQueryRelation)]
#[worth_query(
    to = Label, from = Item, reference(StockSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Labelled;

/// A set that only grows.
#[derive(WorthQueryRelation)]
#[worth_query(
    to = Label, from = Item, reference(StockSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Restricted;

/// Not a set: an ordinary edge, which carries a weight.
#[derive(WorthQueryRelation)]
#[worth_query(
    to = Label, from = Item, reference(StockSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Pinned;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, unique, read_only)]
    pub owner_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

/// `on_hand` adds up across branches; `title` and `shelf` do not.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ItemFacts, fragment = Records, entity = Item)]
pub struct ItemRow {
    #[worth_query(equality, unique, read_only)]
    pub sku: String,
    /// A second key. An item is its own only where both agree.
    #[worth_query(equality, unique, read_only)]
    pub barcode: String,
    pub title: String,
    pub shelf: String,
    pub on_hand: i64,
    /// Keeps the longer text of two that both changed.
    pub notes: String,
    /// Adds up like `on_hand`, and may be any number.
    pub balance: i64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = LabelFacts, fragment = Records, entity = Label)]
pub struct LabelRow {
    #[worth_query(equality, unique, read_only)]
    pub label_text: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MovementFacts, fragment = Records, entity = Movement)]
pub struct MovementRow {
    #[worth_query(equality, unique, read_only)]
    pub movement_id: String,
    /// Received is positive, issued negative.
    pub quantity: i64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = PinFacts)]
pub struct PinRow {
    pub weight: u64,
    pub caption: String,
    /// A counter an edge may not hold yet.
    pub tally: Option<u64>,
}

pub type Weight = RelationFieldSelection<Records, Item, Pinned, PinFacts, u64>;
pub type Caption = RelationFieldSelection<Records, Item, Pinned, PinFacts, String>;

pub fn pin_caption() -> Caption {
    select_relation_field(Records, Item, Pinned, PinFacts, "Caption")
}

pub type Tally = RelationFieldSelection<Records, Item, Pinned, PinFacts, u64>;

pub fn pin_tally() -> Tally {
    select_relation_field(Records, Item, Pinned, PinFacts, "Tally")
}

pub fn pin_weight() -> Weight {
    select_relation_field(Records, Item, Pinned, PinFacts, "Weight")
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(STOCK, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in StockSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.owner_id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(STOCK, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = StockSchema, root = Item, namespace = STOCK, member)]
pub struct ItemView {
    #[worth_query(field = ItemRow::COL.sku)]
    pub sku: String,
    #[worth_query(field = ItemRow::COL.title)]
    pub title: String,
    #[worth_query(field = ItemRow::COL.shelf)]
    pub shelf: String,
    #[worth_query(field = ItemRow::COL.on_hand)]
    pub on_hand: i64,
    #[worth_query(field = ItemRow::COL.notes)]
    pub notes: String,
    #[worth_query(field = ItemRow::COL.balance)]
    pub balance: i64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    result = ItemView, public = true, root = Item, scope = ItemRow::COL.sku, limits = 1, live = whole_result,
)]
pub struct ReadItem {
    #[worth_query(scope)]
    pub sku: String,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = StockSchema, root = Label, namespace = STOCK, member)]
pub struct LabelView {
    #[worth_query(field = LabelRow::COL.label_text)]
    pub label: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    result = LabelView, public = true, root = Label, scope = ItemRow::COL.sku, root_path(Labelled), limits = 16,
)]
pub struct ReadLabels {
    #[worth_query(scope)]
    pub sku: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    result = LabelView, public = true, root = Label, scope = ItemRow::COL.sku, root_path(Restricted), limits = 16,
)]
pub struct ReadRestrictions {
    #[worth_query(scope)]
    pub sku: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    result = LabelView, public = true, root = Label, scope = ItemRow::COL.sku, root_path(Pinned), limits = 16,
)]
pub struct ReadPins {
    #[worth_query(scope)]
    pub sku: String,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = StockSchema, root = Label, namespace = STOCK)]
pub struct PinPayload {
    #[worth_query(relation_field = Weight)]
    pub weight: u64,
    #[worth_query(relation_field = Caption)]
    pub caption: String,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = StockSchema, root = Item, namespace = STOCK, member)]
pub struct ItemPins {
    #[worth_query(relation = Pinned, nested = PinPayload)]
    pub pins: Vec<PinPayload>,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    result = ItemPins, public = true, root = Item, scope = ItemRow::COL.sku, limits = 16,
)]
pub struct ReadPinPayloads {
    #[worth_query(scope)]
    pub sku: String,
}

/// One edit of the stockroom, as data.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Edit {
    Stock {
        title: String,
        on_hand: i64,
    },
    /// Stock an empty item under a barcode of its own.
    StockUnder {
        barcode: String,
    },
    Receive(i64),
    Adjust(i64),
    Retitle(String),
    Reshelve(String),
    Note(String),
    Discard,
    DiscardWithoutObservation,
    Rekey(String),
    StockViaWrite,
    Label(String),
    Unlabel(String),
    Restrict(String),
    Unrestrict(String),
    Pin(String, u64),
    PinWeight(String, u64),
    PinTally(String, u64),
    PinCaption(String, String),
    Unpin(String),
    DependOn(String, u64),
    ChangeDependency(String, u64),
    RemoveDependency(String),
    AddComponent(String),
    RetitleComponent(String, String),
    DiscardComponent(String),
    /// Record a movement of the item, keyed by the edit's `by`.
    Move(i64),
    SeedMovements(usize),
    UpdateMovement(String, i64),
    DeleteMovement(String),
    UnlinkMovement(String),
    RelinkMovement(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    input = EditStockInput, operation = EditStockOp, binding = EditStockBinding,
    scope = OwnerRow::COL.owner_id, scope_const = super::program::OWNER,
    delivery = StockEdited, result = UnitApplicationValueBinding,
    decision = super::handler::Decision, program, principal_only,
    access(
        read_entities: [Item, Label, Movement, Component];
        read_fields: [
            ItemRow::COL.sku, ItemRow::COL.title, ItemRow::COL.shelf, ItemRow::COL.on_hand,
            ItemRow::COL.notes, ItemRow::COL.balance, LabelRow::COL.label_text,
            MovementRow::COL.movement_id, MovementRow::COL.quantity,
            ComponentRow::COL.component_key, ComponentRow::COL.title
        ];
        read_relations: [Labelled, Restricted, Pinned, Moves, DependsOn];
        writes: [
            ItemRow::COL.sku, ItemRow::COL.barcode, ItemRow::COL.title, ItemRow::COL.shelf,
            ItemRow::COL.on_hand, ItemRow::COL.notes, ItemRow::COL.balance,
            MovementRow::COL.movement_id, MovementRow::COL.quantity,
            ComponentRow::COL.component_key, ComponentRow::COL.title,
            Weight => pin_weight(), Weight => pin_tally(), Caption => pin_caption()
        ];
        creates: [Item, Movement, Component];
        deletes: [Item, Movement, Component];
        links: [Labelled, Restricted, Pinned, Moves, DependsOn, OwnedBy];
        unlinks: [Labelled, Restricted, Pinned, Moves, DependsOn, OwnedBy];
    )
)]
pub struct EditStock {
    pub sku: String,
    /// Names the edges this edit adds, so two branches add two edges.
    pub by: u64,
    pub edit: Edit,
}
