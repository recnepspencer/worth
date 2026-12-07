use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryProjection, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

// An independent record read by the producer and outside ReadInput's scope.
pub const ADJUSTMENT: u64 = 3;

pub const HISTORY: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("derived-output-history.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.derived-output-history",
    name = "derived_output_history",
    members(super::program::Contribution)
)]
pub struct Schema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, name = "derived_output_history", bindings = Codecs,
    members(Principal, Mapping, Input, OutputSet, OutputItem))]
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
#[worth_query(entity, aspects(PrincipalFacts), reference(Schema, Records))]
pub struct Principal;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingPrincipal),
    reference(Schema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(InputFacts), reference(Schema, Records))]
pub struct Input;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(SetFacts),
    relations(SetOf),
    reference(Schema, Records)
)]
pub struct OutputSet;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ItemFacts),
    relations(ItemOf),
    reference(Schema, Records)
)]
pub struct OutputItem;

#[derive(WorthQueryRelation)]
#[worth_query(from = Mapping, to = Principal, reference(Schema, Records))]
pub struct MappingPrincipal;

#[derive(WorthQueryRelation)]
#[worth_query(from = OutputSet, to = Input, reference(Schema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target())]
pub struct SetOf;

#[derive(WorthQueryRelation)]
#[worth_query(from = OutputItem, to = OutputSet, reference(Schema, Records),
    owned(key = ItemRow::COL.key, cascade_delete = true),
    cardinality = ApplicationRelationCardinality::exactly_one_target())]
pub struct ItemOf;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = PrincipalFacts, fragment = Records, entity = Principal)]
pub struct PrincipalRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = InputFacts, fragment = Records, entity = Input)]
pub struct InputRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub value: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SetFacts, fragment = Records, entity = OutputSet)]
pub struct SetRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ItemFacts, fragment = Records, entity = OutputItem)]
pub struct ItemRow {
    #[worth_query(equality, read_only)]
    pub key: u64,
    pub value: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(HISTORY, denial)
});
worth_query_principal_binding! {
    pub PrincipalBinding in Schema, mapping Mapping => Principal {
        identity: MappingRow::COL.identity,
        status: MappingRow::COL.status,
        target: MappingPrincipal,
        principal: PrincipalRow::COL.id,
    }
    context pub Context {
        idempotency: u64 = worth_query_identity!(HISTORY, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = Schema, root = Input, namespace = HISTORY, member)]
pub struct InputView {
    #[worth_query(field = InputRow::COL.id)]
    pub id: u64,
    #[worth_query(field = InputRow::COL.value)]
    pub value: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Context, namespace = HISTORY, member,
    result = InputView, public = true, root = Input, scope = InputRow::COL.id,
    cardinality = ExactlyOne, limits = 1)]
pub struct ReadInput {
    #[worth_query(scope)]
    pub id: u64,
}

worth_query_structured_value_binding!(pub ItemProjection for () {
    identity: worth_query_identity!(HISTORY, projection)
});
#[derive(Clone, Debug, WorthQueryProjection)]
#[worth_query(schema = Schema, root = OutputItem, namespace = HISTORY)]
pub struct ItemView {
    #[worth_query(field = ItemRow::COL.key)]
    pub key: u64,
    #[worth_query(field = ItemRow::COL.value)]
    pub value: u64,
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = Schema, root = OutputSet, namespace = HISTORY, member)]
pub struct SetView {
    #[worth_query(field = SetRow::COL.id)]
    pub id: u64,
    #[worth_query(relation = ItemOf, reverse_from = OutputItem, nested = ItemProjection)]
    pub items: Vec<ItemView>,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Context, namespace = HISTORY, member,
    result = SetView, public = true, root = OutputSet, scope = SetRow::COL.id,
    cardinality = ExactlyOne, limits = 16)]
pub struct ReadSet {
    #[worth_query(scope)]
    pub id: u64,
}
