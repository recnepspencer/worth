use super::schema::{BodyDenial, Codecs};
use super::{authored, config, identity, session, ObservedProvider, Vault, VaultSchema};
use std::sync::atomic::Ordering::Relaxed;

use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    authentication::*,
    *,
};
use worth_query_host::{
    facade::{primary_graph::*, KeyVersion, KmsScopeName, SecretRotationDenial},
    GlobalInitialState, Home,
};

#[derive(WorthQuerySchema)]
#[worth_query(fragment, truth = Global, bindings = Codecs, members(Custodian, Scope, GlobalMapping))]
pub struct KeyScopes;

#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(CustodianFacts),
    relations(CanRotate),
    reference(VaultSchema, KeyScopes)
)]
pub struct Custodian;

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(ScopeFacts), reference(VaultSchema, KeyScopes))]
pub struct Scope;

#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(GlobalMappingFacts),
    relations(MapsCustodian),
    reference(VaultSchema, KeyScopes)
)]
pub struct GlobalMapping;

#[derive(WorthQueryRelation)]
#[worth_query(from = Custodian, to = Scope, reference(VaultSchema, KeyScopes))]
pub struct CanRotate;

#[derive(WorthQueryRelation)]
#[worth_query(from = GlobalMapping, to = Custodian, reference(VaultSchema, KeyScopes))]
pub struct MapsCustodian;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = CustodianFacts, fragment = KeyScopes, entity = Custodian)]
pub struct CustodianRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ScopeFacts, fragment = KeyScopes, entity = Scope)]
pub struct ScopeRow {
    #[worth_query(equality, unique, read_only)]
    pub key: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = GlobalMappingFacts, fragment = KeyScopes, entity = GlobalMapping)]
pub struct GlobalMappingRow {
    #[worth_query(equality)]
    pub identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

worth_query_principal_binding! {
    pub CustodianBinding in VaultSchema, mapping GlobalMapping => Custodian {
        identity: GlobalMappingRow::COL.identity,
        status: GlobalMappingRow::COL.status,
        target: MapsCustodian,
        principal: CustodianRow::COL.id,
    }
    context pub RotationContext {
        idempotency: u64 = "vault.rotation.idempotency",
        denial: BodyDenial,
    }
}

worth_query_ability!(pub RotateSecrets scoped_to Scope, in VaultSchema);
worth_query_policy!(pub RotationPolicy in VaultSchema);

#[derive(WorthQuerySchema)]
#[worth_query(fragment, truth = Global, members(CustodianBinding, RotationAccess))]
pub struct RotationContracts;

pub struct RotationAccess;
impl Registration<VaultSchema> for RotationAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<VaultSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<VaultSchema>, ApplicationSchemaDeclarationDenial>
    {
        let ability = RotateSecrets::reference();
        let policy = RotationPolicy::reference();
        Ok(builder.ability(ability).policy(policy).ability_policy(
            ability,
            policy,
            [
                ApplicationAuthorizationPathBuilder::from_principal(Custodian::reference())
                    .forward(CanRotate::reference())
                    .allow(Scope::reference()),
            ],
        ))
    }
}

const SCOPE: &str = "vault.token";

pub(super) fn seed(
    state: &mut GlobalInitialState<'_, VaultSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    fn key<E>(name: &str) -> WorthQueryApplicationEntityKey<VaultSchema, E> {
        WorthQueryApplicationEntityKey::new(name).unwrap()
    }
    state.bind_entity(
        WorthQueryApplicationEntitySeed::new(Scope::reference(), key(SCOPE))
            .field(ScopeRow::COL.key, SCOPE.to_owned()),
    )?;
    for (subject, id) in [("owner", 1_u64), ("reader", 2)] {
        state.bind_entity(
            WorthQueryApplicationEntitySeed::new(Custodian::reference(), key(subject))
                .field(CustodianRow::COL.id, id),
        )?;
        state.bind_entity(
            WorthQueryApplicationEntitySeed::new(GlobalMapping::reference(), key(subject))
                .field(GlobalMappingRow::COL.identity, identity(subject))
                .field(
                    GlobalMappingRow::COL.status,
                    WorthQueryPrincipalMappingStatus::Enabled,
                ),
        )?;
        state.bind_relation(WorthQueryApplicationRelationSeed::new(
            MapsCustodian::reference(),
            format!("map-{subject}"),
            key(subject),
            key(subject),
        ))?;
    }
    state.bind_relation(WorthQueryApplicationRelationSeed::new(
        CanRotate::reference(),
        "owner-rotation",
        key("owner"),
        key(SCOPE),
    ))
}

#[test]
fn global_scope_grant_rotates_the_branch_once_and_preserves_the_digest() {
    use super::schema::{AccountRow, Read, ReadToken, VaultContext};
    use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;

    let provider = ObservedProvider::with_key();
    let home = Home::<Vault>::open_memory(config().with_kms_provider(provider.clone())).unwrap();
    let owner = session(&home, "owner");
    let reader = session(&home, "reader");
    owner.run(authored(1)).unwrap();
    let summary = || {
        owner
            .query(ReadToken { id: 1 })
            .unwrap()
            .remove(0)
            .token
            .unwrap()
    };
    let original = summary().summary().digest;
    let scope = KmsScopeName::new(SCOPE).unwrap();
    let version = KeyVersion::new(2);
    provider
        .local
        .as_ref()
        .unwrap()
        .activate_version(version, [93; 32])
        .unwrap();
    assert!(matches!(
        reader.secrets().rotate_scope_keys(&scope, version),
        Err(SecretRotationDenial::Authorization(_))
    ));
    assert_eq!(provider.unwraps.load(Relaxed), 0);
    let receipt = owner.secrets().rotate_scope_keys(&scope, version).unwrap();
    assert_eq!(receipt.rotated_fields, 1);
    assert!(receipt.revision.is_some());
    assert_eq!(summary().summary().key_version, version);
    assert_eq!(summary().summary().digest, original);
    provider
        .local
        .as_ref()
        .unwrap()
        .retire_version(KeyVersion::new(1))
        .unwrap();
    let ask =
        WorthQueryEligibilityQuestion::new(VaultContext, Read::reference(), AccountRow::COL.id, 1);
    assert_eq!(
        owner
            .secrets()
            .reveal_field(&ask, AccountRow::COL.token)
            .unwrap()
            .expose(),
        super::CANARY
    );
    let retry = owner.secrets().rotate_scope_keys(&scope, version).unwrap();
    assert_eq!(retry.rotated_fields, 0);
    assert!(retry.revision.is_none());
}
