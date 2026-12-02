//! A purchasing desk declared the way an application writes it: records
//! selected by `Row::COL`, with no `legacy_aliases` and no nameable field types.
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace, application_schema::fragment::*,
    authentication::*, worth_query_identity, worth_query_identity_namespace,
    worth_query_native_scalar_bindings, worth_query_principal_binding,
    worth_query_structured_value_binding, WorthQuery, WorthQueryEdit, WorthQueryRecord,
    WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const DESK: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("program-home-dispatch.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.program-home-dispatch.dx",
    name = "program_home_dispatch_dx",
    members(super::program::DeskContribution)
)]
pub struct DeskSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "program_home_dispatch_dx", bindings = Codecs,
    members(Buyer, Mapping, Order)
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
#[worth_query(entity, aspects(BuyerFacts), reference(DeskSchema, Records))]
pub struct Buyer;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingBuyer),
    reference(DeskSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(OrderFacts), reference(DeskSchema, Records))]
pub struct Order;

#[derive(WorthQueryRelation)]
#[worth_query(to = Buyer, from = Mapping, reference(DeskSchema, Records))]
pub struct MappingBuyer;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = BuyerFacts, fragment = Records, entity = Buyer)]
pub struct BuyerRow {
    #[worth_query(equality, unique, read_only)]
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

/// `state` is `DRAFTED` until the order is dispatched to its vendor.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OrderFacts, fragment = Records, entity = Order)]
pub struct OrderRow {
    #[worth_query(equality, unique, read_only)]
    pub po_number: String,
    pub total_cents: u64,
    pub state: String,
}

/// What dispatching changes on an order: both columns at once.
#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Order, aspect = OrderFacts)]
pub struct OrderDispatchEdit {
    #[worth_query(column = OrderRow::COL.total_cents)]
    pub total_cents: FieldEdit<u64>,
    #[worth_query(column = OrderRow::COL.state)]
    pub state: FieldEdit<String>,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(DESK, denial)
});

worth_query_principal_binding! {
    pub BuyerBinding in DeskSchema, mapping Mapping => Buyer {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingBuyer,
        principal: BuyerRow::COL.id,
    }
    context pub Desk {
        idempotency: u64 = worth_query_identity!(DESK, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = DeskSchema, root = Order, namespace = DESK, member)]
pub struct OrderView {
    #[worth_query(field = OrderRow::COL.po_number)]
    pub po_number: String,
    #[worth_query(field = OrderRow::COL.total_cents)]
    pub total_cents: u64,
    #[worth_query(field = OrderRow::COL.state)]
    pub state: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = DeskSchema, context = Desk, namespace = DESK, member,
    result = OrderView, root = Order, scope = OrderRow::COL.po_number,
    cardinality = ExactlyOne, limits = 1,
)]
pub struct ReadOrder {
    #[worth_query(scope)]
    pub po_number: String,
}
