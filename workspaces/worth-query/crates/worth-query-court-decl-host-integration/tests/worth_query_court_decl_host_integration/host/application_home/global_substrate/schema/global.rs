//! Independent global principal mappings, grants and scoped settings.
use super::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::fragment::{Global, Registration},
    worth_query_ability, worth_query_identity_namespace, worth_query_policy, WorthQueryAction,
    WorthQueryRecord, WorthQueryRelation,
};

const UPDATE_SETTING: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth.query.global.settings.update.v1");
const DELETE_SETTING: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth.query.global.settings.delete.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "settings", truth = Global, bindings = Codecs,
    members(Mapping, Actor, Setting, GlobalContext, GlobalAccess)
)]
pub struct GlobalRecords;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MapsTo),
    reference(SettingsSchema, GlobalRecords)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ActorFacts),
    relations(Grant),
    reference(SettingsSchema, GlobalRecords)
)]
pub struct Actor;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(SettingFacts),
    reference(SettingsSchema, GlobalRecords)
)]
pub struct Setting;

#[derive(WorthQueryRelation)]
#[worth_query(to = Actor, from = Mapping, reference(SettingsSchema, GlobalRecords))]
pub struct MapsTo;

#[derive(WorthQueryRelation)]
#[worth_query(to = Setting, from = Actor, reference(SettingsSchema, GlobalRecords))]
pub struct Grant;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = GlobalRecords, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality, unique, read_only)]
    pub identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ActorFacts, fragment = GlobalRecords, entity = Actor)]
pub struct ActorRow {
    #[worth_query(equality, unique, read_only)]
    pub number: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SettingFacts, fragment = GlobalRecords, entity = Setting)]
pub struct SettingRow {
    #[worth_query(equality, unique, read_only)]
    pub key: String,
    #[worth_query(equality, unique)]
    pub value: u64,
    #[worth_query(equality)]
    pub enabled: bool,
}

pub struct GlobalContext;

impl ApplicationBindingContext<SettingsSchema> for GlobalContext {
    type PrincipalBinding = Self;
    type Mapping = Mapping;
    type Principal = Actor;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = UnitApplicationValueBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.global.settings.command.v1";

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        SettingsSchema,
        Self,
        Mapping,
        Actor,
        u64,
        U64ApplicationValueBinding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "SettingsPrincipal",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                    MappingRow::COL.identity,
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    MappingRow::COL.status,
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(MapsTo::reference()),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    ActorRow::COL.number,
                ),
            },
        )
    }
}

impl Registration<SettingsSchema> for GlobalContext {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SettingsSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SettingsSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder.principal_binding(Self::principal_binding()))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = SettingsSchema, context = GlobalContext, namespace = UPDATE_SETTING, member,
    input = SetGlobalInput, operation = SetGlobalOp, binding = SetGlobalBinding,
    result = UnitApplicationValueBinding, decision = (),
    authorize(ChangeSetting),
    access(
        read_fields: [SettingRow::COL.key, SettingRow::COL.value];
        writes: [SettingRow::COL.value];
    )
)]
pub struct SetGlobal {
    #[worth_query(scope = SettingRow::COL.key)]
    pub key: String,
    pub value: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = SettingsSchema, context = GlobalContext, namespace = DELETE_SETTING, member,
    input = DeleteGlobalInput, operation = DeleteGlobalOp, binding = DeleteGlobalBinding,
    result = UnitApplicationValueBinding, decision = (),
    authorize(ChangeSetting),
    access(
        read_fields: [SettingRow::COL.key];
        deletes: [Setting];
    )
)]
pub struct DeleteGlobal {
    #[worth_query(scope = SettingRow::COL.key)]
    pub key: String,
}

worth_query_ability!(pub ChangeSetting scoped_to Setting, in SettingsSchema);
worth_query_policy!(pub SettingPolicy in SettingsSchema);

pub struct GlobalAccess;
impl Registration<SettingsSchema> for GlobalAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SettingsSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SettingsSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let ability = ChangeSetting::reference();
        let policy = SettingPolicy::reference();
        let grant = ApplicationAuthorizationPathBuilder::from_principal(Actor::reference())
            .forward(Grant::reference())
            .where_equal(
                SettingRow::COL.enabled,
                ApplicationEncodedScalarValue::try_new(true).unwrap(),
            )
            .unwrap()
            .allow(Setting::reference());
        let operation = SetGlobalOp::reference()
            .definition()
            .no_external_effect()
            .no_aftermath()
            .finish();
        let deletion = DeleteGlobalOp::reference()
            .definition()
            .no_external_effect()
            .no_aftermath()
            .finish();
        Ok(builder
            .ability(ability)
            .policy(policy)
            .ability_policy(ability, policy, [grant])
            .declared_operation(operation)
            .declared_operation(deletion)
            .application_mutation_binding::<SetGlobalBinding>()
            .application_mutation_binding::<DeleteGlobalBinding>())
    }
}
