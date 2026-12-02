//! The catalog program: the registry and its access join the contribution,
//! and the seeded catalog holds one enrolled clerk.
use std::time::Duration;

use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*,
    worth_query_application_program, WorthQueryApplicationHome, WorthQueryHomeConfig,
};
use worth_query_host::InstallableProgram;

use super::schema::*;

worth_query_decl::facade::worth_query_principal_issuer!(pub StockIssuer);
worth_query_decl::facade::worth_query_authentication_audience!(pub StockAudience);
worth_query_decl::facade::worth_query_authentication_method!(pub LocalProcess);

worth_query_application_program! {
    pub program StockProgram for StockSchema {
        identity: "principal-registry.nominal.dx.program.v1",
        contribution: StockContribution {
            identity: "principal-registry.nominal.dx.contribution.v1",
            members: [Records, accounts::RegistryMembers, StockAccess],
        },
        feature: StockFeature => StockDefinition / StockRuntime {
            identity: "principal-registry.nominal.dx.feature.v1",
            action onboard(
                accounts::OnboardPrincipalBinding,
                accounts::PrincipalOnboarded,
                accounts::OnboardPrincipalHandler
            ) as OnboardAction {};
            action status(
                accounts::SetPrincipalStatusBinding,
                accounts::PrincipalStatusSet,
                accounts::SetPrincipalStatusHandler
            ) as StatusAction {};
        }
    }
}

impl InstallableProgram for StockProgram {
    type Schema = StockSchema;
}

pub type StockHome = WorthQueryApplicationHome<StockSchema, StockProgram>;

pub const CATALOG: &str = "C1";
/// The seeded clerk: (subject, clerk id).
pub const BOSS: (&str, u64) = ("boss", 1);

pub fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(StockIssuer, subject).unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<StockSchema>,
    installed: &WorthQueryInstalledApplicationSchema<StockSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Catalog::reference(),
            WorthQueryApplicationEntityKey::new(CATALOG.to_owned()).unwrap(),
        )
        .field(CatalogRow::COL.catalog_id, CATALOG.to_owned()),
    )?;
    let enabled = WorthQueryPrincipalMappingStatus::Enabled;
    let (subject, clerk) = BOSS;
    accounts::seed_principal(
        graph,
        installed,
        CATALOG,
        subject,
        clerk,
        identity(subject),
        enabled,
    )
}

/// Opens a Memory Home with the seeded catalog.
pub fn open(clock: &WorthQueryAdmissionClock) -> StockHome {
    let build = ApplicationBuildIdentity::parse("5e1f0e1f-0000-4000-8000-5e1f0e1f0000").unwrap();
    let runtime = StockRuntime::new(
        accounts::OnboardPrincipalHandler,
        accounts::SetPrincipalStatusHandler,
    );
    let config = WorthQueryHomeConfig::new(build, (runtime,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    WorthQueryApplicationHome::open_memory(config)
        .unwrap_or_else(|denial| panic!("catalog Home opens: {denial}"))
}

/// Authenticates `subject` as a local process; the graph decides whether it
/// maps to an enabled clerk when it acts.
pub fn principal(
    home: &StockHome,
    clock: &WorthQueryAdmissionClock,
    subject: &str,
) -> WorthQueryAuthenticatedExternalPrincipal<StockSchema> {
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(subject),
        StockAudience,
        LocalProcess,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(home.primary_graph().installed_schema(), clock.clone())
    .expect("local principal admits")
    .authenticate_local(&scope)
    .expect("local principal authenticates")
}
