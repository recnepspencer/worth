//! A closure-answered check costs what its declared shape costs, not what
//! the principal can reach: deterministic counters are equal between worlds
//! that differ only in how much lies beyond the checked pair.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationPathPlan, RelationalAuthorizationSubjectReachPlan,
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalDirection,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::DerivedIndexId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::super::point_check::{crowd, current_snapshot, relations, ENTITY_KIND, RELATION_KIND};
use super::{install_closure, judge, reach_path};

/// The reads a check made, which its evaluation and every later currentness
/// comparison scale with.
#[derive(Debug, Eq, PartialEq)]
struct ClosureWork {
    adjacency_edges_inspected: usize,
    reachability_ranges_read: usize,
    reachability_entries_read: usize,
    reachability_pairs_probed: usize,
}

fn check(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    pair: (EntityId, EntityId),
    path: RelationalAuthorizationPathPlan,
) -> ClosureWork {
    let snapshot = current_snapshot(runtime);
    let judged = judge(execution, runtime, &snapshot, pair, path);
    runtime
        .snapshots()
        .release_snapshot(&snapshot)
        .expect("release");
    assert!(judged.allowed, "{pair:?} reaches");
    ClosureWork {
        adjacency_edges_inspected: judged.counters.adjacency_edges_inspected,
        reachability_ranges_read: judged.counters.reachability_ranges_read,
        reachability_entries_read: judged.counters.reachability_entries_read,
        reachability_pairs_probed: judged.counters.reachability_pairs_probed,
    }
}

/// A rooted tree of the given fan-out and depth. Returns the root, every
/// node, and the first leaf.
fn tree(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    fan_out: usize,
    depth: usize,
) -> (EntityId, Vec<EntityId>, EntityId) {
    let count = (0..=depth).map(|level| fan_out.pow(level as u32)).sum();
    let mut nodes = crowd(execution, runtime, "folder", count);
    nodes.sort_unstable();
    let edges: Vec<_> = (1..count)
        .map(|child| (nodes[(child - 1) / fan_out], nodes[child]))
        .collect();
    relations(execution, runtime, "contains", &edges);
    let first_leaf = (0..depth).fold(0, |node, _| node * fan_out + 1);
    (nodes[0], nodes.clone(), nodes[first_leaf])
}

fn root_to_leaf_work(fan_out: usize) -> ClosureWork {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 8, 1 << 20);
    let (root, _, leaf) = tree(execution, &runtime, fan_out, 3);
    check(
        execution,
        &runtime,
        (root, leaf),
        reach_path(8, Some(closure)),
    )
}

/// The root reaches 1,110 folders in one world and 11,154 in the other; a
/// check of one leaf probes one pair in both.
#[test]
fn closure_check_work_is_equal_at_one_and_ten_times_the_reach() {
    let small = root_to_leaf_work(10);
    assert_eq!(small, root_to_leaf_work(22));
    assert_eq!(small.adjacency_edges_inspected, 0);
    assert_eq!(
        small.reachability_pairs_probed + small.reachability_ranges_read,
        1
    );
}

fn group_work(members: usize) -> ClosureWork {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure = install_closure(&runtime, 8, 1 << 20);
    let mut people = crowd(execution, &runtime, "member", members + 1);
    people.sort_unstable();
    let named = crowd(execution, &runtime, "shared", 3);
    let (group, folder, document) = (named[0], named[1], named[2]);
    let mut edges: Vec<_> = people.iter().map(|person| (*person, group)).collect();
    edges.extend([(group, folder), (folder, document)]);
    relations(execution, &runtime, "membership", &edges);
    // `person -member-> group -contains*-> document`.
    let single = RelationalAuthorizationTraversal::new(
        RELATION_KIND,
        ENTITY_KIND,
        ENTITY_KIND,
        RelationalAuthorizationTraversalDirection::Forward,
    );
    let contains = reach_path(8, Some(closure)).traversals()[0].clone();
    let path = RelationalAuthorizationPathPlan::new([single, contains], []);
    check(execution, &runtime, (people[0], document), path)
}

/// The group's closure holds every member; the check reads the person's own
/// edge and probes one pair, whether the group has 200 members or 20,000.
#[test]
fn closure_check_work_is_independent_of_a_twenty_thousand_member_group() {
    let small = group_work(200);
    assert_eq!(small, group_work(20_000));
    assert!(small.reachability_entries_read + small.reachability_pairs_probed <= 4);
}

/// Listing a 2,000-folder tree reads one closure range; the live walk reads
/// one adjacency list per folder it expands.
#[test]
fn listing_a_two_thousand_folder_tree_reads_one_closure_range() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let closure: DerivedIndexId = install_closure(&runtime, 16, 1 << 20);
    // A binary tree ten levels deep holds 2,047 folders.
    let (root, nodes, _) = tree(execution, &runtime, 2, 10);
    assert_eq!(nodes.len(), 2_047);
    let listed = |closure: Option<DerivedIndexId>| {
        let snapshot = current_snapshot(&runtime);
        let reach = runtime
            .observe_subject_reach(
                RelationalAuthorizationSubjectReachPlan::try_new(
                    snapshot.clone(),
                    root,
                    ENTITY_KIND,
                    ENTITY_KIND,
                    [reach_path(10, closure)],
                    [],
                )
                .expect("a valid listing"),
                execution,
            )
            .expect("listable");
        runtime
            .snapshots()
            .release_snapshot(&snapshot)
            .expect("release");
        let reached = nodes.iter().filter(|node| reach.contains(**node)).count();
        (reached, reach.counters())
    };
    let (indexed, indexed_work) = listed(Some(closure));
    let (live, live_work) = listed(None);
    assert_eq!(indexed, live);
    assert_eq!(indexed, 2_046, "every folder below the root");
    assert_eq!(indexed_work.reachability_ranges_read, 1);
    assert_eq!(indexed_work.adjacency_lists_read, 0);
    // The walk expands every folder above the depth bound: 1,023 lists.
    assert!(live_work.adjacency_lists_read >= 1_023);
}
