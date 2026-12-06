use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQueryAction,
    WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

use super::Schema;

const NAMESPACE: ApplicationIdentityNamespace = worth_query_identity_namespace!("keyed-head.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, bindings = Codecs, members(Principal, Mapping, Cell))]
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
    relations(MappingTarget),
    reference(Schema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(CellFacts), reference(Schema, Records))]
pub struct Cell;

#[derive(WorthQueryRelation)]
#[worth_query(from = Mapping, to = Principal, reference(Schema, Records))]
pub struct MappingTarget;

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
#[worth_query(bindings = Codecs, aspect = CellFacts, fragment = Records, entity = Cell)]
pub struct CellRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub value: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(NAMESPACE, denial)
});

worth_query_principal_binding! {
    pub PrincipalBinding in Schema, mapping Mapping => Principal {
        identity: MappingRow::COL.identity,
        status: MappingRow::COL.status,
        target: MappingTarget,
        principal: PrincipalRow::COL.id,
    }
    context pub Context {
        idempotency: u64 = worth_query_identity!(NAMESPACE, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = Schema, context = Context, namespace = NAMESPACE, member,
    input = SetInput, operation = SetOp, binding = SetBinding, delivery = Set,
    body, program, reads(Cell)
)]
pub struct SetValue {
    #[worth_query(scope = CellRow::COL.id)]
    pub id: u64,
    pub value: u64,
}

pub struct Access;

pub fn ability() -> ApplicationAbilityRef<Schema, Access, Principal> {
    ApplicationAbilityRef::from_schema_identifiers("WriteAndObserve", "Principal")
}

impl OperationRequiresAbility<SetOp> for Access {}

impl Registration<Schema> for Access {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        let principal = Principal::reference();
        let ability = ability();
        let policy = ApplicationPolicyRef::<Schema, Access>::from_schema_identifier("AccessPolicy");
        let path = ApplicationAuthorizationPathBuilder::from_principal(principal).allow(principal);
        Ok(builder
            .policy(policy)
            .ability(ability)
            .ability_policy(ability, policy, [path])
            .operation_requires_ability(SetOp::reference(), ability))
    }
}
