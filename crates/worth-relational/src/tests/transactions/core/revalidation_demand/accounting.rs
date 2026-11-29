//! A revalidation demand widens judgement without claiming or paying for
//! mutations it never made.

use super::fixtures::*;
use crate::tests::support::*;
use crate::transactions::data::CommitTopology;
use crate::validation::data::InvariantGroupSet;

#[test]
fn a_demand_reports_no_invalidation_and_keeps_flat_entity_topology() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = strictness_runtime();
    let target = create_entity(execution, &runtime, COMPLIANT_NAME);

    let mut transaction = test_owner_begin_transaction_for_main(&runtime);
    transaction
        .push_batch(
            revalidation_batch("account-demand", [target]),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("staging stays within configured resource budgets");
    let outcome = transaction
        .commit(execution, &runtime)
        .expect("the compliant record remains valid");

    assert_eq!(
        outcome.structural_summary().invariant_groups,
        InvariantGroupSet::empty(),
        "rejudgement selects rules but must not publicly claim invalidation"
    );
    assert_eq!(
        outcome.structural_summary().commit_topology,
        CommitTopology::FlatEntityBatch,
        "an unchanged-record demand is not a graph mutation"
    );
    release_test_commit_snapshot(&runtime, &outcome);
}

#[test]
fn demand_clone_cost_does_not_scale_with_unrelated_partition_population() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let sparse = demand_clone_cost(execution, 4);
    let populated = demand_clone_cost(execution, 40);

    assert_eq!(
        populated, sparse,
        "one demanded record must clone the same narrow working set regardless of bystander count"
    );
}

fn demand_clone_cost(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    bystanders: usize,
) -> (usize, usize) {
    let runtime = strictness_runtime();
    let target = create_entity(execution, &runtime, COMPLIANT_NAME);
    for ordinal in 0..bystanders {
        let _ = create_entity(execution, &runtime, &format!("bystander-{ordinal}"));
    }

    let mut transaction = test_owner_begin_transaction_for_main(&runtime);
    transaction
        .push_batch(
            revalidation_batch("bounded-clone", [target]),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("staging stays within configured resource budgets");
    let outcome = transaction
        .commit(execution, &runtime)
        .expect("the compliant record remains valid");
    let cost = (
        outcome.complexity_delta().partitions_cloned,
        outcome.complexity_delta().entity_slots_cloned,
    );
    release_test_commit_snapshot(&runtime, &outcome);
    cost
}
