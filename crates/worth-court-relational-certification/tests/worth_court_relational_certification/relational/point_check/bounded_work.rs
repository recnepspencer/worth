//! A point check's graph work is bounded by the cheaper end of its path, not
//! by how much the principal or the scope can reach.
//!
//! Both courts compare deterministic observation counters between a small
//! and a large world that differ only on the far side of the path.
use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::RelationalAuthorizationObservationPlan;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_testkit_relational::durable_publication::memory_runtime;
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

use super::{crowd, current_snapshot, entity, forward_path, relations, ENTITY_KIND};

/// The edges a check read and the dependencies it retained, which is what
/// its evaluation and its later currentness checks scale with.
#[derive(Debug, Eq, PartialEq)]
struct GraphWork {
    adjacency_lists_read: usize,
    adjacency_edges_inspected: usize,
    relation_records_inspected: usize,
    retained_dependencies: usize,
}

fn two_hop_check(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    principal: EntityId,
    scope: EntityId,
) -> GraphWork {
    let snapshot = current_snapshot(runtime);
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot,
        principal,
        scope,
        ENTITY_KIND,
        ENTITY_KIND,
        [forward_path(2)],
    )
    .expect("two-hop path is valid");
    let evidence = runtime
        .observe_authorization(plan, execution)
        .expect("observable");
    assert!(evidence.paths()[0].matched());
    let path = &evidence.paths()[0];
    let counters = evidence.counters();
    GraphWork {
        adjacency_lists_read: counters.adjacency_lists_read,
        adjacency_edges_inspected: counters.adjacency_edges_inspected,
        relation_records_inspected: counters.relation_records_inspected,
        retained_dependencies: path.entities().len()
            + path.relations().len()
            + path.adjacency_lists().len()
            + path.fields().len(),
    }
}

/// `principal -keeps-> ledger -holds-> invoice`, one invoice edited.
fn ledger_world(
    execution: &ExecutionRequest<'_, '_>,
    ledgers: usize,
    invoices_per_ledger: usize,
) -> GraphWork {
    let runtime = memory_runtime();
    let principal = entity(execution, &runtime, "keeper");
    let ledger_ids = crowd(execution, &runtime, "ledger", ledgers);
    let keeps: Vec<_> = ledger_ids
        .iter()
        .map(|ledger| (principal, *ledger))
        .collect();
    relations(execution, &runtime, "keeps", &keeps);
    let invoices = crowd(
        execution,
        &runtime,
        "invoice",
        ledgers * invoices_per_ledger,
    );
    let holds: Vec<_> = invoices
        .iter()
        .enumerate()
        .map(|(ordinal, invoice)| (ledger_ids[ordinal / invoices_per_ledger], *invoice))
        .collect();
    relations(execution, &runtime, "holds", &holds);
    let target = invoices[invoices_per_ledger / 2];
    two_hop_check(execution, &runtime, principal, target)
}

#[test]
fn point_check_work_is_independent_of_principal_reach() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let narrow = ledger_world(execution, 1, 1_000);
    // Debug-build seeding bounds the court at 10x; the release pitch run
    // measures the same shape at 50k.
    let broad = ledger_world(execution, 5, 2_000);

    assert_eq!(broad, narrow);
    assert!(broad.adjacency_edges_inspected <= 4, "{broad:?}");
    assert!(broad.retained_dependencies <= 12, "{broad:?}");
}

/// `user -member-> group -shares-> doc`: the doc's group has `members`
/// members, the user belongs to three groups.
fn shared_group_world(execution: &ExecutionRequest<'_, '_>, members: usize) -> GraphWork {
    let runtime = memory_runtime();
    let user = entity(execution, &runtime, "user");
    let doc = entity(execution, &runtime, "doc");
    let groups = crowd(execution, &runtime, "group", 3);
    let others = crowd(execution, &runtime, "member", members);
    let mut edges: Vec<_> = groups.iter().map(|group| (user, *group)).collect();
    edges.push((groups[0], doc));
    edges.extend(others.iter().map(|member| (*member, groups[0])));
    relations(execution, &runtime, "membership", &edges);
    two_hop_check(execution, &runtime, user, doc)
}

#[test]
fn point_check_work_is_independent_of_scope_fan_in() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let small = shared_group_world(execution, 200);
    let large = shared_group_world(execution, 5_000);

    assert_eq!(large, small);
    assert!(large.adjacency_edges_inspected <= 128, "{large:?}");
    assert!(large.retained_dependencies <= 128, "{large:?}");
}
