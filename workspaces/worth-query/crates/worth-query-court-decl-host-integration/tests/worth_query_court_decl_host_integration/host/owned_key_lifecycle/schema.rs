use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQueryRecord,
    WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const KEYS: ApplicationIdentityNamespace = worth_query_identity_namespace!("owned-key.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.owned-key",
    name = "owned_key_lifecycle",
    members(super::program::Contribution)
)]
pub struct Schema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, name = "owned_key_lifecycle", bindings = Codecs, members(Principal, Mapping, Parent, Child))]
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
#[worth_query(entity, aspects(ParentFacts), reference(Schema, Records))]
pub struct Parent;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ChildFacts),
    relations(ChildOf),
    reference(Schema, Records)
)]
pub struct Child;

#[derive(WorthQueryRelation)]
#[worth_query(from = Mapping, to = Principal, reference(Schema, Records))]
pub struct MappingPrincipal;

#[derive(WorthQueryRelation)]
#[worth_query(
    from = Child, to = Parent, reference(Schema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target(),
    owned(key = ChildRow::COL.key, cascade_delete = true)
)]
pub struct ChildOf;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = PrincipalFacts, fragment = Records, entity = Principal)]
pub struct PrincipalRow {
    #[worth_query(equality, read_only)]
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
#[worth_query(bindings = Codecs, aspect = ParentFacts, fragment = Records, entity = Parent)]
pub struct ParentRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ChildFacts, fragment = Records, entity = Child)]
pub struct ChildRow {
    #[worth_query(equality)]
    pub key: u64,
    pub value: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(KEYS, denial)
});

worth_query_principal_binding! {
    pub PrincipalBinding in Schema, mapping Mapping => Principal {
        identity: MappingRow::COL.identity,
        status: MappingRow::COL.status,
        target: MappingPrincipal,
        principal: PrincipalRow::COL.id,
    }
    context pub Context {
        idempotency: u64 = worth_query_identity!(KEYS, idempotency),
        denial: BodyDenial,
    }
}
