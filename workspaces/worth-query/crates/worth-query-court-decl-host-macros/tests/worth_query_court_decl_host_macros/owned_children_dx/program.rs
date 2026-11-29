//! The sketch program, its seeded sketches and its one local principal.
use std::time::Duration;

use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*,
    worth_query_application_program, WorthQueryApplicationHome, WorthQueryHomeConfig,
    WorthQuerySessionRunDenial,
};

use super::handler::SketchEditor;
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(SketchMethod);
worth_query_decl::facade::worth_query_authentication_audience!(SketchAudience);
worth_query_decl::facade::worth_query_principal_issuer!(SketchIssuer);

worth_query_application_program! {
    pub program SketchProgram for SketchSchema {
        identity: "owned-children.dx.program.v1",
        contribution: SketchContribution {
            identity: "owned-children.dx.contribution.v1",
            members: [Records, OwnerBinding],
        },
        feature: SketchFeature => SketchDefinition / SketchRuntime {
            identity: "owned-children.dx.feature.v1",
            action edit(EditSketchBinding, SketchEdited, SketchEditor) as EditSketchAction {};
        }
    }
}

pub type SketchHome = WorthQueryApplicationHome<SketchSchema, SketchProgram>;
pub type RunDenial = WorthQuerySessionRunDenial<WorthQueryOperationBodyDenial>;

pub const SKETCHES: [u64; 2] = [1, 2];

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<SketchSchema>,
    installed: &WorthQueryInstalledApplicationSchema<SketchSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed
            .principal_binding(OwnerBinding::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
        1_u64,
        identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for sketch in SKETCHES {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Sketch::reference(),
                WorthQueryApplicationEntityKey::new(format!("sketch-{sketch}")).unwrap(),
            )
            .field(SketchRow::COL.sketch_id, sketch)
            .field(SketchRow::COL.stamp, 0),
        )?;
    }
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Extrude::reference(),
            WorthQueryApplicationEntityKey::new("extrude-1").unwrap(),
        )
        .field(ExtrudeRow::COL.extrude_id, 1),
    )?;
    Ok(())
}

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(SketchIssuer, "owner").unwrap()
}

fn config(
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryHomeConfig<'static, SketchSchema, SketchProgram> {
    let build = ApplicationBuildIdentity::parse("5d0c5d0c-5d0c-4d0c-8d0c-5d0c5d0c5d1b").unwrap();
    WorthQueryHomeConfig::new(build, (SketchRuntime::new(SketchEditor),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed))
}

pub fn open(path: &std::path::Path, clock: &WorthQueryAdmissionClock) -> SketchHome {
    WorthQueryApplicationHome::open_directory(path, config(clock))
        .unwrap_or_else(|denial| panic!("sketch Home opens: {denial}"))
}

pub fn open_memory(clock: &WorthQueryAdmissionClock) -> SketchHome {
    WorthQueryApplicationHome::open_memory(config(clock))
        .unwrap_or_else(|denial| panic!("sketch Memory Home opens: {denial}"))
}

pub fn owner(
    home: &SketchHome,
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryAuthenticatedExternalPrincipal<SketchSchema> {
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(),
        SketchAudience,
        SketchMethod,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(home.primary_graph().installed_schema(), clock.clone())
    .expect("local principal admits")
    .authenticate_local(&scope)
    .expect("local principal authenticates")
}
