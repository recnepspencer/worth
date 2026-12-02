//! One-hop neighborhoods: every edge and its payload for the owner; for a
//! contractor, only edges whose both ends it reaches, and never a payload.
use std::collections::BTreeMap;

use worth_query_host::facade::inspect::{DynamicEdge, DynamicFieldValue, InspectDenial};

use super::*;

/// A `Plans` edge from `sprint` to `task`, carrying `points` in its payload
/// column where it is shown.
fn planned(sprint: &str, task: &str, points: Option<((String, String), u64)>) -> DynamicEdge {
    let payload = points.map(|(column, points)| (column, DynamicFieldValue::U64(points)));
    DynamicEdge {
        relation: "Plans".to_owned(),
        source_entity: "Sprint".to_owned(),
        source_key: sprint.to_owned(),
        target_entity: "Task".to_owned(),
        target_key: task.to_owned(),
        payload: payload.into_iter().collect(),
    }
}

#[test]
fn an_owner_is_shown_a_plans_payload_and_a_contractor_the_same_edge_without_it() {
    let board = Board::open(50);
    let main = board.owner().branch();
    board.open_task(main, PUBLIC_SPRINT, "OPS-9", 5);
    let owner = board
        .owner()
        .inspect()
        .neighborhood("Task", "OPS-9", limit(16))
        .unwrap();
    let points = board.column("Plans", "Points");
    let shown = planned(PUBLIC_SPRINT, "OPS-9", Some((points, 5)));
    assert_eq!(owner.incoming, [shown]);
    assert!(owner.outgoing.is_empty() && !owner.truncated);
    let contractor = board.contractor();
    let shown = contractor
        .inspect()
        .neighborhood("Task", "OPS-9", limit(16))
        .unwrap();
    assert_eq!(shown.incoming, [planned(PUBLIC_SPRINT, "OPS-9", None)]);
    assert_eq!(shown.incoming[0].payload, BTreeMap::new());
}

#[test]
fn a_contractor_is_shown_only_edges_whose_both_ends_it_reaches() {
    let board = Board::open(50);
    let owner = board
        .owner()
        .inspect()
        .neighborhood("Task", "OPS-1", limit(16))
        .unwrap();
    let mut sprints: Vec<_> = owner
        .incoming
        .iter()
        .map(|edge| &edge.source_key[..])
        .collect();
    sprints.sort_unstable();
    assert_eq!(sprints, [SECRET_SPRINT, PUBLIC_SPRINT]);
    let [cites] = &owner.outgoing[..] else {
        panic!("OPS-1 cites its memo: {owner:?}");
    };
    assert_eq!(
        (&cites.relation[..], &cites.target_entity[..]),
        ("Cites", "Memo")
    );
    assert!(cites.target_key.starts_with('#'));

    let contractor = board.contractor();
    let inspect = contractor.inspect();
    let shown = inspect.neighborhood("Task", "OPS-1", limit(16)).unwrap();
    assert_eq!(shown.incoming, [planned(PUBLIC_SPRINT, "OPS-1", None)]);
    assert!(shown.outgoing.is_empty(), "a memo is never reached");
    assert!(!shown.truncated, "hidden edges are not counted");

    let sprint = inspect
        .neighborhood("Sprint", PUBLIC_SPRINT, limit(16))
        .unwrap();
    let tasks: Vec<_> = sprint
        .outgoing
        .iter()
        .map(|edge| &edge.target_key[..])
        .collect();
    assert_eq!(tasks, ["BUG-1", "BUG-2", "OPS-1", "OPS-2", "UX-1"]);
    assert_eq!(
        inspect.neighborhood("Sprint", SECRET_SPRINT, limit(16)),
        Err(InspectDenial::Unavailable)
    );
}

#[test]
fn a_neighborhood_keeps_outgoing_edges_first_within_its_limit() {
    let board = Board::open(0);
    let owner = board.owner();
    let hood = owner
        .inspect()
        .neighborhood("Task", "OPS-1", limit(1))
        .unwrap();
    assert_eq!((hood.outgoing.len(), hood.incoming.len()), (1, 0));
    assert!(hood.truncated);
    let whole = owner
        .inspect()
        .neighborhood("Task", "OPS-1", limit(3))
        .unwrap();
    assert_eq!((whole.outgoing.len(), whole.incoming.len()), (1, 2));
    assert!(!whole.truncated);
}
