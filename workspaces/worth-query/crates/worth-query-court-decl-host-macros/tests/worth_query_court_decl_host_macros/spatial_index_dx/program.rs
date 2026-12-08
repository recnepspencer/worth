//! The spatial program: `EdgeBoxes` installs the provider value its Home
//! configuration carries, `EdgeBounds` installs from its declaration alone.
use std::{sync::Arc, time::Duration};

use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::{ApplicationAbilityRef, CanonicalF64};
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    branches::BranchAuthorization, domain::WorthQueryInstalledApplicationSchema,
    eligibility::WorthQueryEligibilityQuestion, primary_graph::*, worth_query_application_program,
    WorthQueryHomeConfig,
};
use worth_query_host::{Home, InstallableProgram};

use super::decision_hits::{EditItemBinding, EditItemHandler, ItemEdited};
use super::edge_boxes::{provider, EdgeBoxProvider, ProviderState};
use super::indexed_scope::{self, IndexedScope};
use super::ordinary_scope::{self, *};
use super::schema::*;
use super::survey::{self, FoldsAtCommit, Surveyor};

worth_query_decl::facade::worth_query_authentication_method!(SpatialMethod);
worth_query_decl::facade::worth_query_authentication_audience!(SpatialAudience);
worth_query_decl::facade::worth_query_principal_issuer!(SpatialIssuer);

fixture_owner_authorization!(FixtureOwnerAuthorization for SpatialSchema in Records, Owner;
    AddEdgeOp, CurveEdgeOp, SetRealizationOp,
);

worth_query_application_program! {
    pub program SpatialProgram for SpatialSchema {
        identity: "spatial.dx.program.v1",
        rules: ApplicationRuleList<
            ApplicationRuleAt<
                ApplicationLocalRuleRef<SpatialSchema, SpatialFeature, FoldsAtCommit>,
                ApplicationCommitBoundary,
            >,
            ApplicationRuleList<
                ApplicationRuleAt<
                    ApplicationLocalRuleRef<SpatialSchema, SpatialFeature, IndexedScope>,
                    ApplicationCommitBoundary,
                >,
                ApplicationRuleList<
                    ApplicationRuleAt<
                        ApplicationLocalRuleRef<SpatialSchema, SpatialFeature, RealizationIntegrity>,
                        ApplicationCommitBoundary,
                    >,
                    ApplicationRuleLeaf,
                >,
            >,
        >,
        contribution: SpatialContribution {
            identity: "spatial.dx.contribution.v1",
            members: [Records, OwnerBinding, FixtureOwnerAuthorization],
        },
        managed_indexes: [EdgeBounds, RealizationBounds],
        feature: SpatialFeature => SpatialDefinition / SpatialRuntime {
            identity: "spatial.dx.feature.v1",
            schema: |schema| {
                schema.operation_managed_index_read::<FindEdgesBinding, _, _>(
                    SurveyModelOp::reference(),
                )
            };
            managed_index edge_boxes(EdgeBoxes, EdgeBoxProvider) {
                install: |registration| registration.with_fold();
            };
            query(ReadEdgesBinding) { definition: ReadEdgesQuery::definition(); };
            query(FindEdgesBinding) { definition: FindEdgesQuery::definition(); };
            query(FindBoundsBinding) { definition: FindBoundsQuery::definition(); };
            query(FindStraightBinding) { definition: FindStraightQuery::definition(); };
            body_action(AddEdgeBinding, EdgeAdded) { operation: add_edge_operation(); };
            body_action(CurveEdgeBinding, EdgeCurved) { operation: curve_edge_operation(); };
            body_action(SetRealizationBinding, RealizationSet) { operation: set_realization_operation(); };
            action survey(SurveyModelBinding, ModelSurveyed, Surveyor) {};
            action edit_item(EditItemBinding, ItemEdited, EditItemHandler) {};
            invariant(FoldsAtCommit) {
                definition: survey::definition();
                rule: survey::resolve;
            };
            invariant(IndexedScope) {
                definition: indexed_scope::definition();
                rule: indexed_scope::resolve;
            };
            invariant(RealizationIntegrity) {
                definition: ordinary_scope::definition();
                rule: ordinary_scope::resolve;
            };
        }
    }
}

impl InstallableProgram for SpatialProgram {
    type Schema = SpatialSchema;

    fn branch_authorization() -> Option<BranchAuthorization<SpatialSchema>> {
        let owner = || {
            WorthQueryEligibilityQuestion::new(
            Studio,
            ApplicationAbilityRef::<SpatialSchema, FixtureOwnerAuthorization, Owner>::from_schema_identifiers(
                "RunFixtureOperations", "Owner",
            ),
            OwnerRow::COL.owner_id,
            1_u64,
        )
        };
        Some(
            BranchAuthorization::reading(owner())
                .creating(owner())
                .merging(owner())
                .deleting(owner()),
        )
    }
}

fn owner_identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(SpatialIssuer, "owner").unwrap()
}

pub fn local_owner() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        owner_identity(),
        SpatialAudience,
        SpatialMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}

/// One straight edge per `edges` entry: its id and its closed corners.
fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<SpatialSchema>,
    installed: &WorthQueryInstalledApplicationSchema<SpatialSchema>,
    edges: &[(u64, [f64; 3], [f64; 3])],
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed
            .principal_binding(OwnerBinding::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
        1_u64,
        owner_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    let model = || WorthQueryApplicationEntityKey::new(MODEL.to_owned()).unwrap();
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Model::reference(), model())
            .field(ModelRow::COL.model_id, MODEL.to_owned()),
    )?;
    if edges.iter().any(|(id, _, _)| *id == OTHER_EDGE) {
        ordinary_scope::seed_realization(graph)?;
    }
    for (id, min, max) in edges {
        let key = || WorthQueryApplicationEntityKey::new(format!("edge-{id}")).unwrap();
        let [min_x, min_y, min_z] = min.map(CanonicalF64::from_f64);
        let [max_x, max_y, max_z] = max.map(CanonicalF64::from_f64);
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Edge::reference(), key())
                .field(EdgeRow::COL.edge_id, *id)
                .field(EdgeRow::COL.min_x, min_x)
                .field(EdgeRow::COL.min_y, min_y)
                .field(EdgeRow::COL.min_z, min_z)
                .field(EdgeRow::COL.max_x, max_x)
                .field(EdgeRow::COL.max_y, max_y)
                .field(EdgeRow::COL.max_z, max_z),
        )?;
        // Edge 0 belongs to no model, so neither index holds it.
        if *id == 0 {
            continue;
        }
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            ModelEdges::reference(),
            format!("model-edge-{id}"),
            if *id == OTHER_EDGE {
                WorthQueryApplicationEntityKey::new(OTHER_MODEL.to_owned()).unwrap()
            } else {
                model()
            },
            key(),
        ))?;
    }
    Ok(())
}

pub fn open(
    edges: Vec<(u64, [f64; 3], [f64; 3])>,
    state: &Arc<ProviderState>,
    clock: &WorthQueryAdmissionClock,
) -> Home<SpatialProgram> {
    open_on(None, edges, state, clock)
}

pub(super) fn open_on(
    path: Option<&std::path::Path>,
    edges: super::Edges,
    state: &Arc<ProviderState>,
    clock: &WorthQueryAdmissionClock,
) -> Home<SpatialProgram> {
    let config = configured(edges, state, clock);
    match path {
        Some(path) => Home::open_directory(path, config),
        None => Home::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("spatial Home opens: {denial}"))
}

pub(super) fn configured(
    edges: super::Edges,
    state: &Arc<ProviderState>,
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryHomeConfig<'static, SpatialSchema, SpatialProgram> {
    let runtime = SpatialRuntime::builder()
        .survey(Surveyor)
        .edit_item(EditItemHandler)
        .edge_boxes(provider(state))
        .build()
        .expect("every handler and provider is supplied");
    let build = ApplicationBuildIdentity::parse("5b0c5d0c-5d0c-4d0c-8d0c-5d0c5d0c5d2b").unwrap();
    let rows = 6 + edges.len() as u64 * 2;
    WorthQueryHomeConfig::new(build, (runtime,))
        .with_initial_state_rows(rows)
        .with_clock(clock.clone())
        .with_initial_state(move |_, graph, installed| seed(graph, installed, &edges))
}
