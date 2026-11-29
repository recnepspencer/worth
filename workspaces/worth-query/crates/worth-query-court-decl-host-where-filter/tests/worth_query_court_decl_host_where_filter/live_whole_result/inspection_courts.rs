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

#[test]
fn connectivity_retains_exact_edge_facts_and_refuses_undisclosed_influence() {
    let directory = std::env::temp_dir().join(format!(
        "worth-inspect-connectivity-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    let home = open_inspection_home(
        Location::Directory(directory.clone()),
        &(1..=6)
            .map(|key| seed(key, if key == 6 { "p2" } else { "p1" }, "open", None))
            .collect::<Vec<_>>(),
        &[(1, 2), (2, 3), (3, 1), (4, 5)],
    );
    let scope = request_scope();
    let reader = authenticate_operator(home.runtime().installed_schema(), &scope);
    let admin = authenticate_reviewer(home.runtime().installed_schema(), &scope);
    let session = home.session(&reader);
    let pin = session.snapshot().unwrap();
    let subjects = lineage()
        .resolve_at::<TaskLineage, _>(&pin)
        .unwrap()
        .subjects;
    let id = |key| {
        subjects
            .iter()
            .find(|(_, row)| row.key == key)
            .unwrap()
            .0
            .entity
    };
    let mut cycle = vec![id(1), id(2), id(3)];
    cycle.sort();
    let mut pair = vec![id(4), id(5)];
    pair.sort();
    let mut expected = vec![cycle, pair];
    expected.sort();
    let before = topology(Select::Components).inspect_at(&pin).unwrap();
    assert_eq!(before.connectivity, Graph::Components(expected));
    let mut neighbors = vec![id(2), id(3)];
    neighbors.sort();
    assert_eq!(
        topology(Select::Neighbors(id(1)))
            .inspect_at(&pin)
            .unwrap()
            .connectivity,
        Graph::Neighbors(neighbors.clone())
    );
    assert_eq!(
        topology(Select::BreadthFirst(id(1)))
            .inspect_at(&pin)
            .unwrap()
            .connectivity,
        Graph::BreadthFirst(std::iter::once(id(1)).chain(neighbors).collect())
    );
    assert!(matches!(
        connectivity(LimitedTopologyIntent { project: "p1".into() }, Select::Components).inspect_at(&pin),
        Err(worth_query_host::facade::application_entry::WorthQueryApplicationRequestQueryDenial::Execution(cause))
            if matches!(cause.kind(), worth_query_host::facade::primary_graph::WorthQueryApplicationOneShotDenialKind::ProjectionUnavailable)
    ));
    let walk = |subject, maximum_depth, maximum_nodes| {
        let request = connectivity(subject, Select::Components);
        WorthQueryRelationWalkRequest {
            subject: request.subject,
            read: request.read,
            relation_slot: request.relation_slot,
            root: id(1),
            limits: WorthQueryRelationWalkLimits {
                maximum_depth,
                maximum_nodes,
            },
            budget: request.budget,
        }
    };
    let subject = || TopologyIntent {
        project: "p1".into(),
    };
    assert_eq!(
        session
            .bounded_relation_walk(walk(subject(), 2, 3))
            .unwrap()
            .connectivity,
        Graph::BreadthFirst(vec![id(1), id(2), id(3)]),
    );
    assert!(matches!(
        session.bounded_relation_walk(walk(subject(), 1, 3)),
        Err(worth_query_host::facade::application_entry::WorthQueryApplicationRequestQueryDenial::Execution(cause))
            if matches!(cause.kind(), worth_query_host::facade::primary_graph::WorthQueryApplicationOneShotDenialKind::WorkLimitExceeded)
    ));
    assert!(matches!(
        session.bounded_relation_walk(walk(subject(), 2, 2)),
        Err(worth_query_host::facade::application_entry::WorthQueryApplicationRequestQueryDenial::Execution(cause))
            if matches!(cause.kind(), worth_query_host::facade::primary_graph::WorthQueryApplicationOneShotDenialKind::WorkLimitExceeded)
    ));
    let limited = connectivity(
        LimitedTopologyIntent {
            project: "p1".into(),
        },
        Select::Components,
    );
    assert!(matches!(
        session.bounded_relation_walk(WorthQueryRelationWalkRequest {
            subject: limited.subject,
            read: limited.read,
            relation_slot: limited.relation_slot,
            root: id(1),
            limits: WorthQueryRelationWalkLimits { maximum_depth: 2, maximum_nodes: 3 },
            budget: limited.budget,
        }),
        Err(worth_query_host::facade::application_entry::WorthQueryApplicationRequestQueryDenial::Execution(cause))
            if matches!(cause.kind(), worth_query_host::facade::primary_graph::WorthQueryApplicationOneShotDenialKind::ProjectionUnavailable)
    ));
    let mut other_scope = lineage();
    other_scope.subject.project = "p2".into();
    other_scope.read = WorthQueryGovernedReadAccess::new(
        ReadBoard::reference(),
        InspectBoard::reference(),
        ReadBoardAccess {
            project: "p2".into(),
        },
    );
    other_scope.metadata = WorthQueryGovernedReadAccess::new(
        ReadBoard::reference(),
        InspectBoard::reference(),
        ReadBoardAccess {
            project: "p2".into(),
        },
    );
    let other = other_scope
        .resolve_at::<TaskLineage, _>(&pin)
        .unwrap()
        .subjects[0]
        .0
        .entity;
    let absent_from_scope = topology(Select::Neighbors(other)).inspect_at(&pin);
    assert!(matches!(
        absent_from_scope,
        Err(worth_query_host::facade::application_entry::WorthQueryApplicationRequestQueryDenial::Execution(cause))
            if matches!(cause.kind(), worth_query_host::facade::primary_graph::WorthQueryApplicationOneShotDenialKind::ProjectionUnavailable)
    ));
    assert!(topology(Select::Components)
        .inspect(&home.session(&admin))
        .is_err());

    commit(
        &home,
        &home.session(&admin),
        mutate_op("p1", 2, 3, 4, 0, ""),
        1,
    );
    let current = topology(Select::Components).inspect(&session).unwrap();
    assert!(
        matches!(&current.connectivity, Graph::Components(parts) if parts.len() == 1 && parts[0].len() == 5)
    );
    let pinned = topology(Select::Components).inspect_at(&pin).unwrap();
    assert_eq!(pinned.connectivity, before.connectivity);
    let evidence =
        |read: &worth_query_host::facade::connectivity::WorthQueryConnectivityRead<Topology>,
         entity| {
            read.vertex_observations
                .iter()
                .find(|source| source.source_root() == entity)
                .unwrap()
                .idempotency_identity()
                .bytes()
        };
    assert_eq!(evidence(&pinned, id(3)), evidence(&before, id(3)));
    assert_ne!(evidence(&current, id(3)), evidence(&before, id(3)));
    assert_eq!(evidence(&current, id(5)), evidence(&before, id(5)));
    drop(pin);
    close_directory_home(home);
    std::fs::remove_dir_all(directory).unwrap();
}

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
    let pin = main.snapshot().unwrap();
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
    let changes = lineage()
        .compare_preview_to_main::<TaskLineage, _>(&main, &preview)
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
