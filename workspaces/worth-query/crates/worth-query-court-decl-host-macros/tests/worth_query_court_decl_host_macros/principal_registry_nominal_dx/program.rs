//! The catalog program: the registry and its access join the contribution,
//! and the seeded catalog holds one enrolled clerk.
use std::{path::Path, time::Duration};

use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    primary_graph::*, worth_query_application_program, WorthQueryApplicationHome,
    WorthQueryHomeConfig,
};
use worth_query_host::{GlobalInitialState, InstallableProgram};

use super::schema::*;

worth_query_decl::facade::worth_query_principal_issuer!(pub StockIssuer);
worth_query_decl::facade::worth_query_authentication_audience!(pub StockAudience);
worth_query_decl::facade::worth_query_authentication_method!(pub LocalProcess);

worth_query_application_program! {
    pub program StockProgram for StockSchema {
        identity: "principal-registry.nominal.dx.program.v1",
        contribution: StockContribution {
            identity: "principal-registry.nominal.dx.contribution.v1",
            members: [Shelves],
        },
        feature: StockFeature => StockDefinition / StockRuntime {
            identity: "principal-registry.nominal.dx.feature.v1",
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
    state: &mut GlobalInitialState<'_, StockSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    state.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Catalog::reference(),
            WorthQueryApplicationEntityKey::new(CATALOG.to_owned()).unwrap(),
        )
        .field(CatalogRow::COL.catalog_id, CATALOG.to_owned()),
    )?;
    let enabled = WorthQueryPrincipalMappingStatus::Enabled;
    let (subject, clerk) = BOSS;
    accounts::seed_principal(state, CATALOG, subject, clerk, identity(subject), enabled)
}

pub fn open(clock: &WorthQueryAdmissionClock, path: Option<&Path>, initialize: bool) -> StockHome {
    let build = ApplicationBuildIdentity::parse("5e1f0e1f-0000-4000-8000-5e1f0e1f0000").unwrap();
    let runtime = StockRuntime::new();
    let config = WorthQueryHomeConfig::new(build, (runtime,))
        .with_clock(clock.clone())
        .with_global_initial_state(move |state| {
            assert!(initialize, "global initialization must not rerun on reopen");
            seed(state)
        });
    match path {
        Some(path) => WorthQueryApplicationHome::open_directory(path, config),
        None => WorthQueryApplicationHome::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("catalog Home opens: {denial:?}"))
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
