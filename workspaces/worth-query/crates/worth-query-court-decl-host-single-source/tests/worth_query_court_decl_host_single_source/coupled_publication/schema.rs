use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const RECORDS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("coupled-publication.court.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.coupled-publication.court",
    name = "coupled_publication",
    members(super::program::Contribution)
)]
pub struct Schema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, name = "coupled_publication", bindings = Codecs,
    members(Group, Mapping, Owner, Input, First, Second))]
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
#[worth_query(entity, aspects(GroupFacts), reference(Schema, Records))]
pub struct Group;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingGroup),
    reference(Schema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(OwnerFacts),
    relations(OwnerGroup),
    reference(Schema, Records)
)]
pub struct Owner;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = GroupFacts, fragment = Records, entity = Group)]
pub struct GroupRow {
    #[worth_query(equality, read_only)]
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

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub key: String,
    pub edit: u64,
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = Schema, root = Owner, namespace = RECORDS, member)]
pub struct OwnerView {
    #[worth_query(field = OwnerRow::COL.id)]
    pub owner: u64,
    #[worth_query(field = OwnerRow::COL.key)]
    pub key: String,
    #[worth_query(field = OwnerRow::COL.edit)]
    pub edit: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = Schema, context = Local, namespace = RECORDS, member,
    result = OwnerView, public = true, root = Owner, scope = OwnerRow::COL.id,
    cardinality = ExactlyOne, limits = 1)]
pub struct ReadOwner {
    #[worth_query(scope)]
    pub owner: u64,
}

#[derive(WorthQueryRelation)]
#[worth_query(from = Mapping, to = Group, reference(Schema, Records))]
pub struct MappingGroup;

#[derive(WorthQueryRelation)]
#[worth_query(from = Owner, to = Group, reference(Schema, Records))]
pub struct OwnerGroup;

macro_rules! keyed_child {
    ($entity:ident, $facts:ident, $row:ident, $relation:ident, $parent:ident,
     $read:ident, $view:ident) => {
        #[derive(Clone, Copy, WorthQuerySchema)]
        #[worth_query(
            entity,
            aspects($facts),
            relations($relation),
            reference(Schema, Records)
        )]
        pub struct $entity;

        #[derive(WorthQueryRecord)]
        #[worth_query(bindings = Codecs, aspect = $facts, fragment = Records, entity = $entity)]
        pub struct $row {
            #[worth_query(equality, unique, read_only)]
            pub key: String,
            pub value: u64,
        }

        #[derive(WorthQueryRelation)]
        #[worth_query(from = $entity, to = $parent, reference(Schema, Records),
                    cardinality = ApplicationRelationCardinality::exactly_one_target(),
                    owned(key = $row::COL.key, cascade_delete = true))]
        pub struct $relation;

        #[derive(Clone, Debug, WorthQueryRow)]
        #[worth_query(schema = Schema, root = $entity, namespace = RECORDS, member)]
        pub struct $view {
            #[worth_query(field = $row::COL.key)]
            pub key: String,
            #[worth_query(field = $row::COL.value)]
            pub value: u64,
        }

        #[derive(Clone, Debug, WorthQuery)]
        #[worth_query(schema = Schema, context = Local, namespace = RECORDS, member,
                    result = $view, public = true, root = $entity, scope = OwnerRow::COL.id, root_path(reverse($relation)),
                    cardinality = OptionalOne, limits = 1)]
        pub struct $read {
            #[worth_query(scope)]
            pub owner: u64,
        }
    };
}

keyed_child!(Input, InputFacts, InputRow, InputOf, Owner, ReadInput, InputView);
keyed_child!(First, FirstFacts, FirstRow, FirstOf, Owner, ReadFirst, FirstView);
keyed_child!(
    Second,
    SecondFacts,
    SecondRow,
    SecondOf,
    Owner,
    ReadSecond,
    SecondView
);

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(RECORDS, denial)
});

worth_query_principal_binding! {
    pub LocalGroup in Schema, mapping Mapping => Group {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingGroup,
        principal: GroupRow::COL.id,
    }
    context pub Local {
        idempotency: u64 = worth_query_identity!(RECORDS, idempotency),
        denial: BodyDenial,
    }
}
