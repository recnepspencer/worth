//! Predecessor data declared with ordinary branch-scoped records.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_ability, worth_query_identity, worth_query_identity_namespace, worth_query_policy,
    worth_query_principal_binding, WorthQueryAction, WorthQueryRecord, WorthQueryRelation,
    WorthQuerySchema,
};
use worth_query_host::facade::{
    branches::BranchAuthorization, domain::WorthQueryInstalledApplicationSchema,
    eligibility::WorthQueryEligibilityQuestion, primary_graph::*, worth_query_application_program,
};
use worth_query_host::InstallableProgram;

use super::{
    program::{identity, BOSS, CATALOG},
    schema::{BodyDenial, Codecs, Shelves},
};

const LEGACY: worth_query_decl::facade::application_identity::ApplicationIdentityNamespace =
    worth_query_identity_namespace!("stock.registry.predecessor");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.principal-registry.nominal.dx",
    name = "principal_registry_nominal_dx",
    members(LegacyContribution)
)]
pub struct LegacySchema;

pub struct AccountCodecs;
impl BindingSet for AccountCodecs {
    type Work<'a> = ValueDecodeAdmission<'a>;
    fn with_admission<T>(
        work: &mut Self::Work<'_>,
        read: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
    ) -> T {
        read(work)
    }
}
impl Scalar<WorthQueryExternalPrincipalIdentity> for AccountCodecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for AccountCodecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
    const WRITABLE: bool = true;
}

#[derive(WorthQuerySchema)]
#[worth_query(fragment, bindings = AccountCodecs, members(PrincipalAccount))]
pub struct Accounts;

#[derive(WorthQuerySchema)]
#[worth_query(fragment, bindings = Codecs, members(Clerk, Catalog))]
pub struct Records;

#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(PrincipalAccountFacts),
    relations(PrincipalAccountTarget),
    reference(LegacySchema, Accounts)
)]
pub struct PrincipalAccount;

#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ClerkFacts),
    relations(PrincipalDirectory),
    reference(LegacySchema, Records)
)]
pub struct Clerk;

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(CatalogFacts), reference(LegacySchema, Records))]
pub struct Catalog;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = AccountCodecs, aspect = PrincipalAccountFacts, fragment = Accounts, entity = PrincipalAccount)]
pub struct AccountRow {
    #[worth_query(equality, unique, read_only)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ClerkFacts, fragment = Records, entity = Clerk)]
pub struct ClerkRow {
    #[worth_query(equality, unique, read_only)]
    pub clerk_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = CatalogFacts, fragment = Records, entity = Catalog)]
pub struct CatalogRow {
    #[worth_query(equality, unique, read_only)]
    pub catalog_id: String,
}

#[derive(WorthQueryRelation)]
#[worth_query(to = Clerk, from = PrincipalAccount, reference(LegacySchema, Accounts))]
pub struct PrincipalAccountTarget;

#[derive(WorthQueryRelation)]
#[worth_query(to = Catalog, from = Clerk, reference(LegacySchema, Records), cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit)]
pub struct PrincipalDirectory;

worth_query_principal_binding! {
    pub Registry in LegacySchema, mapping PrincipalAccount => Clerk {
        identity: AccountRow::COL.external_identity,
        status: AccountRow::COL.status,
        target: PrincipalAccountTarget,
        principal: <ClerkRow as RecordColumnMember<{ column_member("clerk_id") }>>::Selector = ClerkRow::COL.clerk_id,
    }
    context pub LegacyAccount {
        idempotency: u64 = worth_query_identity!(LEGACY, idempotency),
        denial: BodyDenial,
    }
}

worth_query_ability!(pub ManageCatalog scoped_to Catalog, in LegacySchema);
worth_query_policy!(pub CatalogPolicy in LegacySchema);

pub struct CatalogAccess;
impl Registration<LegacySchema> for CatalogAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<LegacySchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<LegacySchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(builder
            .ability(ManageCatalog::reference())
            .policy(CatalogPolicy::reference())
            .ability_policy(
                ManageCatalog::reference(),
                CatalogPolicy::reference(),
                [
                    ApplicationAuthorizationPathBuilder::from_principal(Clerk::reference())
                        .forward(PrincipalDirectory::reference())
                        .allow(Catalog::reference()),
                ],
            ))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = LegacySchema, context = LegacyAccount, namespace = LEGACY, member,
    input = SetStatusInput, operation = SetStatusOperation, binding = SetStatusBinding,
    delivery = StatusSet, result = UnitApplicationValueBinding, body, program, principal_only,
)]
pub struct SetStatus {
    #[worth_query(scope = AccountRow::COL.external_identity)]
    pub account: WorthQueryExternalPrincipalIdentity,
}

worth_query_application_program! {
    pub program LegacyProgram for LegacySchema {
        identity: "stock.registry.predecessor.program",
        contribution: LegacyContribution {
            identity: "stock.registry.predecessor.contribution",
            members: [Shelves, Accounts, Records, Registry, CatalogAccess],
        },
        feature: LegacyFeature => LegacyDefinition / LegacyRuntime {
            identity: "stock.registry.predecessor.feature",
            body_action(SetStatusBinding, StatusSet) as ChangeStatus {
                operation: SetStatusOperation::reference().typed_body()
                    .assign(AccountRow::COL.status, WorthQueryPrincipalMappingStatus::Disabled)
                    .finish_pure_definition().unwrap();
            };
        }
    }
}

impl InstallableProgram for LegacyProgram {
    type Schema = LegacySchema;

    fn branch_authorization() -> Option<BranchAuthorization<LegacySchema>> {
        let manages = || {
            WorthQueryEligibilityQuestion::new(
                LegacyAccount,
                ManageCatalog::reference(),
                CatalogRow::COL.catalog_id,
                CATALOG.to_owned(),
            )
        };
        Some(BranchAuthorization::reading(manages()).creating(manages()))
    }
}

pub fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<LegacySchema>,
    installed: &WorthQueryInstalledApplicationSchema<LegacySchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let (subject, id) = BOSS;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Catalog::reference(),
            WorthQueryApplicationEntityKey::new(CATALOG).unwrap(),
        )
        .field(CatalogRow::COL.catalog_id, CATALOG.to_owned()),
    )?;
    let registry = installed.principal_binding(Registry::reference()).unwrap();
    graph.bind_principal(
        &registry,
        WorthQueryApplicationPrincipalKey::new(subject).unwrap(),
        id,
        identity(subject),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        PrincipalDirectory::reference(),
        "catalog-owner",
        WorthQueryApplicationEntityKey::new(subject).unwrap(),
        WorthQueryApplicationEntityKey::new(CATALOG).unwrap(),
    ))
}
