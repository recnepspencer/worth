//! The sketch program over two seeded sketches, opened in memory or a directory.
use std::time::Duration;

use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*,
    worth_query_application_program, WorthQueryHomeConfig,
};
use worth_query_host::Home;

use super::element::*;
use super::probe::*;
use super::reads::*;
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(SketchMethod);
worth_query_decl::facade::worth_query_authentication_audience!(SketchAudience);
worth_query_decl::facade::worth_query_principal_issuer!(SketchIssuer);

pub struct SketchFeature;
impl ApplicationFeature<SketchSchema> for SketchFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "owned-view.dx.feature.v1";
}

worth_query_application_program! {
    pub feature SketchActions<SketchSchema> for SketchFeature => SketchRuntime {
        action draw(DrawBinding, ElementsDrawn, ElementHandler) as DrawAction {};
        action rename(RenameBinding, ElementRenamed, ElementHandler) as RenameAction {};
        action solve(SolveElementBinding, ElementSolved, ElementHandler) as SolveAction {};
        action inspect(InspectElementBinding, ElementInspected, ElementHandler) as InspectAction {};
        action list(ListElementsBinding, ElementsListed, ElementHandler) as ListAction {};
        action stamp(StampBinding, SketchStamped, ElementHandler) as StampAction {};
        action probe(ProbeBinding, SketchProbed, ElementHandler) as ProbeAction {};
        action ungranted_relation(UngrantedRelationBinding, RelationProbed, ElementHandler) as UngrantedRelationAction {};
        action ungranted_key(UngrantedKeyBinding, KeyProbed, ElementHandler) as UngrantedKeyAction {};
        body_action(RetireSketchBinding, SketchRetired) as RetireSketchAction {
            operation: RetireSketchOp::reference().typed_body()
                .delete(Sketch::reference()).finish_pure_definition();
        };
        action count_elements(CountElementsBinding, ElementsCounted, ElementHandler) as CountElementsAction {};
    }
}

worth_query_application_program! {
    pub program SketchProgram for SketchSchema {
        identity: "owned-view.dx.program.v1",
        rules: ApplicationRuleLeaf,
        contribution: SketchContribution {
            identity: "owned-view.dx.contribution.v1",
            members: [Records, OwnerBinding],
        },
        feature_definition: SketchActions,
    }
}
impl worth_query_host::InstallableProgram for SketchProgram {
    type Schema = SketchSchema;
}

/// The seeded sketches.
pub const SKETCHES: [u64; 2] = [1, 2];

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(SketchIssuer, "owner").unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<SketchSchema>,
    installed: &WorthQueryInstalledApplicationSchema<SketchSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(OwnerBinding::reference())
        .unwrap();
    graph.bind_principal(
        &binding,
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
            .field(SketchRow::COL.id, sketch)
            .field(StampRow::COL.stamp, 0_u64),
        )?;
    }
    Ok(())
}

fn config(
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryHomeConfig<'static, SketchSchema, SketchProgram> {
    let build = ApplicationBuildIdentity::parse("0d0c0d0c-0e0f-4e0f-8e0f-0e0f0e0f0e0f").unwrap();
    let runtime = SketchRuntime::new(
        ElementHandler,
        ElementHandler,
        ElementHandler,
        ElementHandler,
        ElementHandler,
        ElementHandler,
        ElementHandler,
        ElementHandler,
        ElementHandler,
        ElementHandler,
    );
    WorthQueryHomeConfig::new(build, (runtime,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed))
}

/// Opens a Memory Home, or opens or reopens a Directory Home at `path`.
pub fn open(
    clock: &WorthQueryAdmissionClock,
    path: Option<&std::path::Path>,
) -> Home<SketchProgram> {
    match path {
        Some(path) => Home::<SketchProgram>::open_directory(path, config(clock)),
        None => Home::<SketchProgram>::open_memory(config(clock)),
    }
    .unwrap_or_else(|denial| panic!("sketch Home opens: {denial:?}"))
}

pub fn local_owner() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity(),
        SketchAudience,
        SketchMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}
