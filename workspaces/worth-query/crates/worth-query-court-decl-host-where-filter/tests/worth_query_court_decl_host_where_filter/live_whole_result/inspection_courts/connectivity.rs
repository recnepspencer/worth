use super::*;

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
    let pin = session.pin_snapshot().unwrap();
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
    let closure = session.graph().closure(walk(subject(), 2, 3)).unwrap();
    assert_eq!(
        closure.connectivity,
        Graph::DirectedClosure([id(1), id(2), id(3)].into())
    );
    let mut reverse = walk(subject(), 2, 3);
    reverse.root = id(5);
    assert_eq!(
        session.graph().closure(reverse).unwrap().connectivity,
        Graph::DirectedClosure([id(5)].into())
    );
    assert!(
        session
            .graph()
            .reaches(walk(subject(), 2, 3), id(3))
            .unwrap()
            .reached
    );
    assert!(
        !session
            .graph()
            .reaches(walk(subject(), 2, 3), id(4))
            .unwrap()
            .reached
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
