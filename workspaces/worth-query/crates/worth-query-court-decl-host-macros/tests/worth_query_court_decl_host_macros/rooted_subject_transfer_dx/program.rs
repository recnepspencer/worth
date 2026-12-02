//! Program definition, seeding (`BWI`, `ZRH`, `mira`, `sofia`, `tessa`), and
//! Home open/reopen helpers for Memory and Directory storage modes.
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::{
    ApplicationSchemaDeclarationBuilder, ApplicationSchemaDeclarationDenial,
};
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*,
    application_contribution::{
        WorthQueryApplicationContributionContracts, WorthQueryApplicationContributionSetup,
        WorthQueryFeatureDefinition,
    },
    application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema,
    primary_graph::*,
    runtime::time::ControlledTime,
    worth_query_application_program, WorthQueryApplicationHome, WorthQueryHomeConfig,
};

use super::controls::{self, AdvanceBinding, ProposeBinding, PublishBinding, StartBinding};
use super::enroll::{enroll_dossier_operation, DossierEnrolled, EnrollDossierBinding};
use super::grants::{ENROLL, PROPOSE, PUBLISH, PURPOSE, READ_DEFINITION, READ_SUBJECT, START};
use super::schema::*;
use super::transfer::{
    self, DossierSiteTransferred, TransferDossierSiteBinding, TransferDossierSiteHandler,
};
use super::{BWI, ZRH};

worth_query_decl::facade::worth_query_authentication_method!(TransferMethod);
worth_query_decl::facade::worth_query_authentication_audience!(TransferAudience);
worth_query_decl::facade::worth_query_principal_issuer!(TransferIssuer);

pub struct TransferFeature;
impl ApplicationFeature<TransferSchema> for TransferFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "rooted-subject-transfer.dx.feature.v1";
}

worth_query_application_program! {
    pub feature TransferActions<TransferSchema> for TransferFeature => TransferRuntime {
        body_action(EnrollDossierBinding, DossierEnrolled) as EnrollDossierAction {
            operation: enroll_dossier_operation();
        };
        action transfer(TransferDossierSiteBinding, DossierSiteTransferred, TransferDossierSiteHandler)
            as TransferDossierAction {};
    }
}

pub struct TransferDefinition;

impl ApplicationFeatureDefinition<TransferSchema> for TransferDefinition {
    type Outputs = <TransferActions as ApplicationFeatureDefinition<TransferSchema>>::Outputs;
    fn members(
        schema: ApplicationSchemaDeclarationBuilder<TransferSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<TransferSchema> {
        let schema =
            <TransferActions as ApplicationFeatureDefinition<TransferSchema>>::members(schema);
        controls::declare(transfer::declare(schema))
    }
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![
            ApplicationFeatureSpec::root::<TransferSchema, TransferFeature>()
                .action::<EnrollDossierBinding, DossierEnrolled>()
                .finish_action()
                .action::<TransferDossierSiteBinding, DossierSiteTransferred>()
                .finish_action()
                .native_action::<PublishBinding>()
                .finish_action()
                .native_action::<StartBinding>()
                .finish_action()
                .native_action::<ProposeBinding>()
                .finish_action()
                .native_action::<AdvanceBinding>()
                .finish_action()
                .finish(),
        ]
    }
}

impl Registration<TransferSchema> for TransferDefinition {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TransferSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<TransferSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(<Self as ApplicationFeatureDefinition<TransferSchema>>::declare_members(builder))
    }
}

impl WorthQueryFeatureDefinition<TransferSchema> for TransferDefinition {
    type Configuration = TransferRuntime;
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<TransferSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        <TransferActions as WorthQueryFeatureDefinition<TransferSchema>>::contracts(contracts)
    }
    fn configure(
        runtime: TransferRuntime,
        setup: &mut WorthQueryApplicationContributionSetup<'_, TransferSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        <TransferActions as WorthQueryFeatureDefinition<TransferSchema>>::configure(runtime, setup)
    }
}

worth_query_application_program! {
    pub program TransferProgram for TransferSchema {
        identity: "rooted-subject-transfer.dx.program.v1",
        rules: ApplicationRuleLeaf,
        contribution: TransferContribution {
            identity: "rooted-subject-transfer.dx.contribution.v1",
            members: [Records, UserBinding],
        },
        feature_definition: TransferDefinition,
    }
}

impl worth_query_host::InstallableProgram for TransferProgram {
    type Schema = TransferSchema;
}

pub type TransferHome = WorthQueryApplicationHome<TransferSchema, TransferProgram>;

pub const MIRA: &str = "mira";
pub const SOFIA: &str = "sofia";
pub const TESSA: &str = "tessa";

fn identity(principal: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(TransferIssuer, principal).unwrap()
}

fn key<Entity>(value: &str) -> WorthQueryApplicationEntityKey<TransferSchema, Entity> {
    WorthQueryApplicationEntityKey::new(value.to_owned()).unwrap()
}

fn grant(
    graph: &mut WorthQueryPrimaryGraphBootstrap<TransferSchema>,
    grantee: &str,
    site: &str,
    action: &str,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let grant_id = format!("grant-{grantee}-{site}-{action}");
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Grant::reference(), key(&grant_id))
            .field(GrantFacts::grant_id(), grant_id.clone())
            .field(GrantFacts::action(), action.to_owned())
            .field(GrantFacts::purpose(), PURPOSE.to_owned())
            .field(GrantFacts::status(), "active".to_owned())
            .field(GrantFacts::not_before(), 0_u64)
            .field(GrantFacts::not_after(), u64::MAX),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        Grantee::reference(),
        &format!("{grant_id}-grantee"),
        key(grantee),
        key(&grant_id),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantSite::reference(),
        &format!("{grant_id}-site"),
        key(&grant_id),
        key(site),
    ))
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<TransferSchema>,
    installed: &WorthQueryInstalledApplicationSchema<TransferSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(UserBinding::reference())
        .unwrap();
    let enabled = WorthQueryPrincipalMappingStatus::Enabled;
    for (number, principal) in [(1_u64, MIRA), (2, SOFIA), (3, TESSA)] {
        let key = WorthQueryApplicationPrincipalKey::new(principal).unwrap();
        graph.bind_principal(&binding, key, number, identity(principal), enabled)?;
    }
    for site in [BWI, ZRH] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Site::reference(), key(site))
                .field(SiteFacts::site_code(), site.to_owned())
                .field(SiteFacts::active(), true),
        )?;
    }
    let site_actions = [PUBLISH, START, PROPOSE, READ_SUBJECT, READ_DEFINITION];
    for action in site_actions {
        grant(graph, MIRA, BWI, action)?;
        grant(graph, SOFIA, ZRH, action)?;
    }
    for site in [BWI, ZRH] {
        grant(graph, TESSA, site, ENROLL)?;
    }
    Ok(())
}

pub fn open(trusted_time: Arc<ControlledTime>, directory: Option<&Path>) -> TransferHome {
    let build = ApplicationBuildIdentity::parse("a2b70000-0000-4000-8000-a2b700000001").unwrap();
    let config =
        WorthQueryHomeConfig::new(build, (TransferRuntime::new(TransferDossierSiteHandler),))
            .with_initial_state(|_, graph, installed| seed(graph, installed))
            .with_authorization_time_source(
                WorthQueryRuntimeClock::from(trusted_time)
                    .with_admission_clock(WorthQueryAdmissionClock::system()),
            );
    match directory {
        None => WorthQueryApplicationHome::open_memory(config),
        Some(path) => WorthQueryApplicationHome::open_directory(path, config),
    }
    .unwrap_or_else(|denial| panic!("transfer Home opens: {denial:?}"))
}

pub struct Caller {
    pub principal: WorthQueryAuthenticatedExternalPrincipal<TransferSchema>,
    pub scope: WorthQueryRequestScope,
}

pub fn caller(schema: &WorthQueryInstalledApplicationSchema<TransferSchema>, name: &str) -> Caller {
    let clock = WorthQueryAdmissionClock::system();
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    let principal = WorthQueryLocalProcessPrincipal::new(
        identity(name),
        TransferAudience,
        TransferMethod,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(schema, clock)
    .expect("local principal admits")
    .authenticate_local(&scope)
    .expect("local principal authenticates");
    Caller { principal, scope }
}
