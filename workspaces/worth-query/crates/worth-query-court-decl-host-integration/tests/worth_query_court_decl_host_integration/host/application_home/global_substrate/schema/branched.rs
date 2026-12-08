//! A branch-local grant whose holder can change its enabled flag.
use super::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace, application_schema::fragment::Registration,
    worth_query_ability, worth_query_identity_namespace, worth_query_policy,
    worth_query_structured_value_binding, WorthQueryAction, WorthQueryRecord, WorthQueryRelation,
};
use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

const UPDATE_GRANT: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth.query.global.settings.branch-grant.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, name = "settings", bindings = Codecs, members(Mapping, Actor, Setting))]
pub struct BranchRecords;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MapsTo),
    reference(SettingsSchema, BranchRecords)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ActorFacts),
    relations(Grant),
    reference(SettingsSchema, BranchRecords)
)]
pub struct Actor;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(SettingFacts),
    reference(SettingsSchema, BranchRecords)
)]
pub struct Setting;

#[derive(WorthQueryRelation)]
#[worth_query(to = Actor, from = Mapping, reference(SettingsSchema, BranchRecords))]
pub struct MapsTo;

#[derive(WorthQueryRelation)]
#[worth_query(to = Setting, from = Actor, reference(SettingsSchema, BranchRecords))]
pub struct Grant;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = BranchRecords, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality, unique, read_only)]
    pub identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ActorFacts, fragment = BranchRecords, entity = Actor)]
pub struct ActorRow {
    #[worth_query(equality, unique, read_only)]
    pub number: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SettingFacts, fragment = BranchRecords, entity = Setting)]
pub struct SettingRow {
    #[worth_query(equality, unique, read_only)]
    pub key: String,
    #[worth_query(equality, unique)]
    pub value: u64,
    #[worth_query(equality)]
    pub enabled: bool,
    #[worth_query(optional_record)]
    pub asset: Option<worth_query_decl::facade::blobs::BlobField>,
}

pub struct BranchContext;
worth_query_structured_value_binding!(pub GrantBodyDenial for WorthQueryOperationBodyDenial {
    identity: "worth.query.global.settings.branch-grant.denial.v1"
});

impl ApplicationBindingContext<SettingsSchema> for BranchContext {
    type PrincipalBinding = Self;
    type Mapping = Mapping;
    type Principal = Actor;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = GrantBodyDenial;
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.global.settings.branch-command.v1";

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

impl Registration<SettingsSchema> for BranchContext {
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
    schema = SettingsSchema, context = BranchContext, namespace = UPDATE_GRANT, member,
    input = EnableGrantInput, operation = EnableGrantOp, binding = EnableGrantBinding,
    delivery = GrantChanged, body, program, reads(Setting)
)]
pub struct EnableGrant {
    #[worth_query(scope = SettingRow::COL.key)]
    pub key: String,
    pub enabled: bool,
}

pub fn grant_operation(
) -> ApplicationOperationDefinition<SettingsSchema, EnableGrantOp, EnableGrant> {
    EnableGrantOp::reference()
        .typed_body()
        .assign_input(SettingRow::COL.enabled, EnableGrant::enabled_input())
        .finish_pure_definition()
        .expect("the branch grant flag is a writable input")
}

worth_query_ability!(pub ModifyGrant scoped_to Setting, in SettingsSchema);
worth_query_ability!(pub ChangeSetting scoped_to Setting, in SettingsSchema);
worth_query_policy!(pub BranchGrantPolicy in SettingsSchema);
worth_query_policy!(pub SettingPolicy in SettingsSchema);
impl OperationRequiresAbility<EnableGrantOp> for ModifyGrant {}

pub type GrantKey =
    <SettingRow as fragment::RecordColumnMember<{ fragment::column_member("key") }>>::Selector;

pub fn grant_question<Ability>(
    ability: ApplicationAbilityRef<SettingsSchema, Ability, Setting>,
    key: &str,
) -> WorthQueryEligibilityQuestion<SettingsSchema, BranchContext, Ability, GrantKey> {
    WorthQueryEligibilityQuestion::new(BranchContext, ability, SettingRow::COL.key, key.to_owned())
}

pub struct BranchAccess;
impl Registration<SettingsSchema> for BranchAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SettingsSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SettingsSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let modify = ModifyGrant::reference();
        let use_grant = ChangeSetting::reference();
        let modify_policy = BranchGrantPolicy::reference();
        let use_policy = SettingPolicy::reference();
        let holder = || {
            ApplicationAuthorizationPathBuilder::from_principal(Actor::reference())
                .forward(Grant::reference())
        };
        let target = Setting::reference();
        let enabled = holder()
            .where_equal(
                SettingRow::COL.enabled,
                ApplicationEncodedScalarValue::try_new(true).unwrap(),
            )
            .unwrap()
            .allow(target);
        Ok(builder
            .ability(modify)
            .policy(modify_policy)
            .ability_policy(modify, modify_policy, [holder().allow(target)])
            .ability(use_grant)
            .policy(use_policy)
            .ability_policy(use_grant, use_policy, [enabled])
            .operation_requires_ability(EnableGrantOp::reference(), modify))
    }
}
