use std::num::NonZeroUsize;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationMutationOutcome,
    audit::{
        DisclosedEntityBranchChange as Change, WorthQueryApplicationHistoryCaptureLimits,
        WorthQueryEntityLineageRequest, WorthQueryGovernedReadAccess,
        WorthQueryPreviewBranchDivergenceDenial,
    },
    connectivity::{
        ConnectivityInspectionBudget, SelectedConnectivity as Graph,
        SelectedConnectivityRequest as Select, WorthQueryConnectivityRequest,
        WorthQueryRelationWalkLimits, WorthQueryRelationWalkRequest,
    },
    runtime::ExecutionAllocationPolicy,
    PreviewMode, WorthQueryApplicationHomeLocation as Location, WorthQueryHostSession,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, authenticate_reviewer, request_scope,
};

use super::{
    access::*, inspection_queries::*, mutate_op, mutations::MutateLiveBoard, schema::Schema, seed,
    world::*,
};

fn access() -> WorthQueryGovernedReadAccess<Schema, ReadBoard, InspectBoard, ReadBoardAccess> {
    WorthQueryGovernedReadAccess::new(
        ReadBoard::reference(),
        InspectBoard::reference(),
        ReadBoardAccess {
            project: "p1".into(),
        },
    )
}

fn connectivity<I>(
    subject: I,
    selection: Select,
) -> WorthQueryConnectivityRequest<Schema, I, ReadBoard, InspectBoard, ReadBoardAccess> {
    WorthQueryConnectivityRequest {
        subject,
        read: access(),
        relation_slot: EDGE_SLOT,
        selection,
        budget: ConnectivityInspectionBudget {
            max_entities: 32,
            max_relations: 64,
            max_frontier: 32,
            max_components: 32,
            max_work_units: 512,
        },
    }
}

fn topology(
    selection: Select,
) -> WorthQueryConnectivityRequest<Schema, TopologyIntent, ReadBoard, InspectBoard, ReadBoardAccess>
{
    connectivity(
        TopologyIntent {
            project: "p1".into(),
        },
        selection,
    )
}

fn lineage() -> WorthQueryEntityLineageRequest<
    Schema,
    TaskHistoryIntent,
    ReadBoard,
    InspectBoard,
    ReadBoardAccess,
    ReadBoard,
    InspectBoard,
    ReadBoardAccess,
> {
    WorthQueryEntityLineageRequest {
        subject: TaskHistoryIntent {
            project: "p1".into(),
        },
        read: access(),
        metadata: access(),
        limits: WorthQueryApplicationHistoryCaptureLimits {
            maximum_subjects: NonZeroUsize::new(32).unwrap(),
            maximum_aspects: NonZeroUsize::MIN,
            maximum_source_visits: NonZeroUsize::new(256).unwrap(),
            maximum_owned_bytes: NonZeroUsize::new(64 * 1024).unwrap(),
        },
    }
}

fn commit(
    home: &Home,
    session: &WorthQueryHostSession<'_, Schema, Program>,
    change: MutateLiveBoard,
    key: u64,
) {
    let scope = session.fresh_scope();
    let outcome = session
        .request(&scope)
        .advanced()
        .mutate(change)
        .without_source()
        .idempotency(&key)
        .execute_in_program(home.runtime(), ExecutionAllocationPolicy::SystemAllocation)
        .unwrap_or_else(|cause| panic!("board commit {key}: {cause:?}"));
    assert!(
        matches!(
            outcome,
            WorthQueryApplicationMutationOutcome::Committed { .. }
        ),
        "board commit {key}: {outcome:?}"
    );
}

pub(crate) mod connectivity;

#[test]
fn memory_preview_reports_structural_sharing_and_governed_entity_divergence() {
    let home = open_inspection_home(
        Location::MemoryOnly,
        &[
            seed(1, "p1", "open", None),
            seed(2, "p1", "open", None),
            seed(4, "p1", "open", None),
        ],
        &[],
    );
    let scope = request_scope();
    let reader = authenticate_operator(home.runtime().installed_schema(), &scope);
    let admin = authenticate_reviewer(home.runtime().installed_schema(), &scope);
    let main = home.session(&reader);
    let before = home.inspect_retained_storage().unwrap();
    assert!(before.authoritative_owner_footprint_bytes > 0);
    assert!(before.catalog_owner_footprint_bytes > 0);
    let preview = home
        .fork_preview("inspect", PreviewMode::RelationalOnly)
        .unwrap();
    let forked = home.inspect_retained_storage().unwrap();
    let saved = |storage: &worth_query_host::facade::WorthQueryRetainedStorageDiagnostics| {
        storage.logical_current_root_authoritative_bytes
            - storage.unique_current_root_authoritative_bytes
    };
    assert!(saved(&forked) > saved(&before));
    assert!(
        forked.unique_current_root_authoritative_bytes
            >= before.unique_current_root_authoritative_bytes
    );
    let writer = home.session(&admin).on_branch(preview.branch().unwrap());
    let pin = main.pin_snapshot().unwrap();
    let original = lineage().resolve_at::<TaskLineage, _>(&pin).unwrap();
    assert!(original
        .subjects
        .iter()
        .all(|(lineage, _)| lineage.resolved == [lineage.lineage]));
    let by_key = |key| {
        original
            .subjects
            .iter()
            .find(|(_, row)| row.key == key)
            .unwrap()
            .0
            .clone()
    };

    commit(&home, &writer, mutate_op("p1", 4, 1, 0, 0, "renamed"), 11);
    commit(&home, &writer, mutate_op("p1", 9, 2, 0, 0, ""), 12);
    commit(&home, &writer, mutate_op("p1", 8, 3, 0, 0, "added"), 13);

    commit(
        &home,
        &writer,
        mutate_op("p1", 5, 4, 0, 0, "private note"),
        14,
    );

    let candidate = main.clone().on_branch(preview.branch().unwrap());
    let observed = lineage().resolve::<TaskLineage, _>(&candidate).unwrap();
    let (modified, row) = observed
        .subjects
        .iter()
        .find(|(_, row)| row.key == 1)
        .unwrap();
    assert_eq!(modified, &by_key(1));
    assert_eq!(row.title, "renamed");
    let added = observed
        .subjects
        .iter()
        .find(|(_, row)| row.key == 3)
        .unwrap()
        .0
        .entity;
    let owned = main.clone().into_owned();
    let changes = owned
        .try_with_session(|session| {
            lineage().compare_preview_to_main::<TaskLineage, _>(session, &preview)
        })
        .unwrap();
    assert_ne!(changes.main_commit, changes.preview_commit);
    assert_eq!(changes.changes.len(), 3);
    assert!(changes
        .changes
        .contains(&Change::Modified(by_key(1).entity)));
    assert!(changes.changes.contains(&Change::Deleted(by_key(2).entity)));
    assert!(changes.changes.contains(&Change::Added(added)));
    assert!(matches!(
        lineage().compare_preview_to_main::<TaskLineage, _>(&home.session(&admin), &preview),
        Err(WorthQueryPreviewBranchDivergenceDenial::MainRead(_))
    ));
    commit(&home, &writer, mutate_op("p1", 6, 0, 2, 0, "grant-p1"), 15);
    assert!(matches!(
        lineage().compare_preview_to_main::<TaskLineage, _>(&main, &preview),
        Err(WorthQueryPreviewBranchDivergenceDenial::PreviewRead(_))
    ));
    let changed = home.inspect_retained_storage().unwrap();
    assert!(changed.catalog_artifacts > forked.catalog_artifacts);
    assert!(
        changed.logical_current_root_authoritative_bytes
            > changed.unique_current_root_authoritative_bytes
    );
    drop(pin);
    preview.discard(&home).unwrap();
}
