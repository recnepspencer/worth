use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryProjection, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const LEDGER: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("coupled-ledger.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.coupled-ledger",
    name = "coupled_ledger",
    members(super::program::Contribution)
)]
pub struct Schema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, name = "coupled_ledger", bindings = Codecs, members(Principal, Mapping, Owner, Input))]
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
#[worth_query(
    entity,
    aspects(OwnerKey, OutputFacts),
    relations(UsesInput),
    reference(Schema, Records)
)]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(InputFacts), reference(Schema, Records))]
pub struct Input;

#[derive(WorthQueryRelation)]
#[worth_query(from = Mapping, to = Principal, reference(Schema, Records))]
pub struct MappingPrincipal;

#[derive(WorthQueryRelation)]
#[worth_query(from = Owner, to = Input, reference(Schema, Records), cardinality = ApplicationRelationCardinality::exactly_one_target())]
pub struct UsesInput;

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
#[worth_query(bindings = Codecs, aspect = OwnerKey, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OutputFacts, fragment = Records, entity = Owner)]
pub struct OutputRow {
    pub value: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = InputFacts, fragment = Records, entity = Input)]
pub struct InputRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub value: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(LEDGER, denial)
});
worth_query_principal_binding! {
    pub PrincipalBinding in Schema, mapping Mapping => Principal {
        identity: MappingRow::COL.identity,
        status: MappingRow::COL.status,
        target: MappingPrincipal,
        principal: PrincipalRow::COL.id,
    }
    context pub Context {
        idempotency: u64 = worth_query_identity!(LEDGER, idempotency),
        denial: BodyDenial,
    }
}

worth_query_structured_value_binding!(pub InputViewBinding for () {
    identity: "coupled-ledger.input-view"
});
#[derive(Clone, Debug, WorthQueryProjection)]
#[worth_query(schema = Schema, root = Input, namespace = LEDGER)]
pub struct InputView {
    #[worth_query(field = InputRow::COL.value)]
    pub value: u64,
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = Schema, root = Owner, namespace = LEDGER, member)]
pub struct OwnerView {
    #[worth_query(field = OwnerRow::COL.id)]
    pub id: u64,
    #[worth_query(relation = UsesInput, nested = InputViewBinding)]
    pub input: InputView,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Context, namespace = LEDGER, member,
    result = OwnerView, public = true, root = Owner, scope = OwnerRow::COL.id,
    cardinality = ExactlyOne, limits = 8)]
pub struct ReadOwner {
    #[worth_query(scope)]
    pub owner: u64,
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = Schema, root = Owner, namespace = LEDGER, member)]
pub struct OutputView {
    #[worth_query(field = OutputRow::COL.value)]
    pub value: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Context, namespace = LEDGER, member,
    result = OutputView, public = true, root = Owner, scope = OwnerRow::COL.id,
    cardinality = ExactlyOne, limits = 8)]
pub struct ReadOutput {
    #[worth_query(scope)]
    pub owner: u64,
}
