use std::{path::Path, time::Duration};

use super::{action::*, schema::*};
use worth_query_decl::facade::{application_program::*, application_schema::*, authentication::*};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
        domain::WorthQueryInstalledApplicationSchema, primary_graph::*,
        worth_query_application_program, WorthQueryHomeConfig,
    },
    Home, InstallableProgram,
};

worth_query_decl::facade::worth_query_authentication_method!(Method);
worth_query_decl::facade::worth_query_authentication_audience!(Audience);
worth_query_decl::facade::worth_query_principal_issuer!(Issuer);

pub struct OwnedKeys;
impl ApplicationFeature<Schema> for OwnedKeys {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "owned-key.feature.v1";
}

worth_query_application_program! {
    pub feature Actions<Schema> for OwnedKeys => Runtime {
        action access(AccessBinding, Accessed, Handler) as AccessAction {};
    }
}

worth_query_application_program! {
    pub program Program for Schema {
        identity: "owned-key.program.v1",
        rules: ApplicationRuleLeaf,
        contribution: Contribution {
            identity: "owned-key.contribution.v1",
            members: [Records, PrincipalBinding],
        },
        feature_definition: Actions,
    }
}

impl InstallableProgram for Program {
    type Schema = Schema;
}

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(Issuer, "principal").unwrap()
}

pub fn local_principal() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(identity(), Audience, Method, Duration::from_secs(600))
        .unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed
            .principal_binding(PrincipalBinding::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("principal").unwrap(),
        1_u64,
        identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Parent::reference(),
            WorthQueryApplicationEntityKey::new("parent").unwrap(),
        )
        .field(ParentRow::COL.id, 1_u64),
    )?;
    Ok(())
}

pub fn open(path: Option<&Path>, clock: &WorthQueryAdmissionClock) -> Home<Program> {
    let build = ApplicationBuildIdentity::parse("825dbd69-4c19-45c5-996c-43cef3896cab").unwrap();
    let config = WorthQueryHomeConfig::new(build, (Runtime::new(Handler),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    match path {
        Some(path) => Home::open_directory(path, config),
        None => Home::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("Home opens: {denial:?}"))
}
