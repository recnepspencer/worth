//! A request runtime lives until its last holder; when a request lane's
//! custody ends, its Signal state returns to the installed Bridge's idle lanes
//! only when nothing a finished request held can reach the next one. With
//! `release_decision` the lane reuse courts replay the traces of
//! `specs/lean/reusable_bridge_lane`.
use super::*;
use crate::facade::BridgeExecutionBasisLifecycleSignalStatus;
use crate::signal_runtime::idle_lanes::{
    IDLE_LANE_CAPACITY, LANE_HISTORY_CAPACITY, LANE_LEASE_CAPACITY,
};

#[test]
fn terminal_observer_retains_its_request_runtime_and_releases_it_on_drop() {
    let host_request = crate::policy::BridgeExecutionPolicyBaseline::operational()
        .serial_request(worth_execution::CancellationToken::new(), None);
    let resource_request = worth_execution::ExecutionRequest::serial(&host_request);

    let installed = runtime(BridgeRuntimePolicy::development());
    let lane = installed.fork_managed_request_lane();
    let state = lane.signal_runtime_custody.state_probe();
    let basis = admit(&lane, resource_request);
    let observer = basis.lifecycle_observer();
    drop(lane);

    basis
        .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
        .unwrap();
    assert_eq!(
        observer.observe().unwrap().signal_status(),
        Some(BridgeExecutionBasisLifecycleSignalStatus::Fulfilled)
    );
    assert_eq!(state(), Some((true, 1)));

    drop(observer);
    assert_eq!(state(), None);
}

#[test]
fn managed_request_runtime_lives_until_its_last_request_holder() {
    let host_request = crate::policy::BridgeExecutionPolicyBaseline::operational()
        .serial_request(worth_execution::CancellationToken::new(), None);
    let resource_request = worth_execution::ExecutionRequest::serial(&host_request);

    let installed = runtime(BridgeRuntimePolicy::development());
    for _ in 0..64 {
        let lane = installed.fork_managed_request_lane();
        let state = lane.signal_runtime_custody.state_probe();
        let basis = admit(&lane, resource_request);
        let request = basis.request().clone();
        drop(lane);
        assert_eq!(state(), Some((true, 1)));
        basis
            .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
            .unwrap();
        assert_eq!(state(), Some((true, 1)));
        drop(request);
        assert_eq!(state(), None);
    }
}

#[test]
fn yielded_and_abandoned_requests_release_their_runtime_after_custody_ends() {
    let host_request = crate::policy::BridgeExecutionPolicyBaseline::operational()
        .serial_request(worth_execution::CancellationToken::new(), None);
    let resource_request = worth_execution::ExecutionRequest::serial(&host_request);

    let installed = runtime(BridgeRuntimePolicy::development());
    for yielded in [false, true] {
        let lane = installed.fork_managed_request_lane();
        let state = lane.signal_runtime_custody.state_probe();
        let basis = admit(&lane, resource_request);
        drop(lane);
        if yielded {
            let yielded = basis.yield_execution_basis().unwrap();
            assert_eq!(state(), Some((true, 1)));
            yielded.release();
        } else {
            drop(basis);
        }
        assert_eq!(state(), None);
    }
}

#[test]
fn foreign_last_drop_releases_signal_and_declarations_while_owner_is_alive() {
    let host_request = crate::policy::BridgeExecutionPolicyBaseline::operational()
        .serial_request(worth_execution::CancellationToken::new(), None);
    let execution = worth_execution::ExecutionRequest::serial(&host_request);

    let lane = runtime(BridgeRuntimePolicy::development());
    admit(&lane, execution)
        .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
        .unwrap();

    let state = lane.signal_runtime_custody.state_probe();
    let graph = lane
        .signal_runtime_custody
        .with_runtime(|signal| signal.graph().lifecycle_probe())
        .unwrap();
    assert_eq!(state(), Some((true, 1)));
    assert!(graph.is_live());

    std::thread::spawn(move || drop(lane)).join().unwrap();

    assert!(!graph.is_live());
    assert_eq!(state(), None);
}

#[test]
fn unregister_reclaims_a_declaration_after_its_request_settles() {
    let host_request = crate::policy::BridgeExecutionPolicyBaseline::operational()
        .serial_request(worth_execution::CancellationToken::new(), None);
    let execution = worth_execution::ExecutionRequest::serial(&host_request);
    let lane = runtime(BridgeRuntimePolicy::development());
    let basis = admit(&lane, execution);
    let declaration = basis.request().lowered().clone();
    let state = lane.signal_runtime_custody.state_probe();

    assert!(lane
        .unregister_async_source_declaration(&declaration)
        .is_err());
    assert_eq!(state(), Some((true, 1)));
    basis
        .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
        .unwrap();
    assert!(lane
        .unregister_async_source_declaration(&declaration)
        .unwrap());
    assert!(!lane
        .unregister_async_source_declaration(&declaration)
        .unwrap());
    assert_eq!(state(), Some((true, 0)));

    let renewed = admit(&lane, execution);
    assert_eq!(state(), Some((true, 1)));
    renewed
        .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
        .unwrap();
}

fn admit(
    lane: &RuntimeBridge,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> crate::facade::BridgeBoundExecutionBasis {
    lane.admit_managed_execution_basis(
        managed_intent("custody-attempt"),
        step_contract(),
        truth_basis("snapshot-a"),
        planned_truth_view(lane, execution),
        execution,
    )
    .unwrap()
}

fn admit_atomic(
    lane: &RuntimeBridge,
    attempt: &str,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> crate::facade::BridgeBoundExecutionBasis {
    lane.admit_atomic_execution_basis(
        managed_intent(attempt),
        truth_basis("snapshot-a"),
        planned_truth_view(lane, execution),
        execution,
    )
    .expect("an idle lane admits an atomic request")
}

/// Declared Signal resource nodes and retained request history of a lane.
fn lane_signal_extent(lane: &RuntimeBridge) -> (u64, u64) {
    lane.signal_runtime_custody
        .with_runtime(|signal| {
            let summary = signal.resource_runtime_summary();
            let history = summary.in_flight_request_count()
                + summary.retained_lifecycle_history_count()
                + summary.denied_completion_count()
                + summary.retained_retry_lineage_count();
            (summary.declared_resource_node_count(), history)
        })
        .expect("the lane runs on this thread")
}

#[test]
fn sequential_atomic_lanes_reuse_one_idle_state_with_bounded_declarations_and_history() {
    let host_request = crate::policy::BridgeExecutionPolicyBaseline::operational()
        .serial_request(worth_execution::CancellationToken::new(), None);
    let execution = worth_execution::ExecutionRequest::serial(&host_request);
    let installed = runtime(BridgeRuntimePolicy::development());
    let lanes = 3 * LANE_LEASE_CAPACITY + 7;
    for commit in 0..lanes {
        let lane = installed.fork_managed_request_lane();
        let served = lane.signal_runtime_custody.served_leases();
        assert_eq!(
            served,
            Some(commit % LANE_LEASE_CAPACITY),
            "commit {commit} borrows the idle state until its lease capacity"
        );
        assert_eq!(
            installed.idle_request_lanes.idle_len(),
            0,
            "the state is on loan"
        );
        let basis = admit_atomic(&lane, &format!("attempt-{commit}"), execution);
        let (declared, history) = lane_signal_extent(&lane);
        assert_eq!(
            declared, 1,
            "commit {commit}: one shared atomic node per lane"
        );
        assert!(history <= u64::from(commit % LANE_LEASE_CAPACITY) + 1);
        assert!(history < LANE_HISTORY_CAPACITY + 1);
        basis
            .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
            .unwrap();
        drop(lane);
        let expected_idle = usize::from((commit + 1) % LANE_LEASE_CAPACITY != 0);
        assert_eq!(installed.idle_request_lanes.idle_len(), expected_idle);
    }
}

#[test]
fn lanes_that_are_not_verifiably_idle_are_never_pooled() {
    let host_request = crate::policy::BridgeExecutionPolicyBaseline::operational()
        .serial_request(worth_execution::CancellationToken::new(), None);
    let execution = worth_execution::ExecutionRequest::serial(&host_request);
    let installed = runtime(BridgeRuntimePolicy::development());

    // Aborted: the basis is dropped unfinalized, which cancels its request.
    let lane = installed.fork_managed_request_lane();
    drop(admit_atomic(&lane, "aborted", execution));
    drop(lane);
    assert_eq!(installed.idle_request_lanes.idle_len(), 0);

    // Cancelled by its owner.
    let lane = installed.fork_managed_request_lane();
    admit_atomic(&lane, "cancelled", execution)
        .finalize(BridgeExecutionBasisTerminalDisposition::Cancelled)
        .unwrap();
    drop(lane);
    assert_eq!(installed.idle_request_lanes.idle_len(), 0);

    // Busy: a second atomic request on the same lane keeps its own per-attempt
    // node, so the lane holds a declaration no later lane may inherit.
    let lane = installed.fork_managed_request_lane();
    let first = admit_atomic(&lane, "first", execution);
    let second = admit_atomic(&lane, "second", execution);
    assert_eq!(lane_signal_extent(&lane).0, 2);
    for basis in [first, second] {
        basis
            .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
            .unwrap();
    }
    drop(lane);
    assert_eq!(installed.idle_request_lanes.idle_len(), 0);

    // Managed execution declares a per-attempt node.
    let lane = installed.fork_managed_request_lane();
    lane.admit_managed_execution_basis(
        managed_intent("managed"),
        step_contract(),
        truth_basis("snapshot-a"),
        planned_truth_view(&lane, execution),
        execution,
    )
    .unwrap()
    .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
    .unwrap();
    drop(lane);
    assert_eq!(installed.idle_request_lanes.idle_len(), 0);

    // A held request keeps the lane's custody, and the state, on loan.
    let lane = installed.fork_managed_request_lane();
    let basis = admit_atomic(&lane, "held", execution);
    let request = basis.request().clone();
    basis
        .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
        .unwrap();
    drop(lane);
    assert_eq!(installed.idle_request_lanes.idle_len(), 0);
    drop(request);
    assert_eq!(installed.idle_request_lanes.idle_len(), 1);

    // Concurrent lanes each borrow a state; the pool keeps at most its bound.
    let lanes: Vec<_> = (0..IDLE_LANE_CAPACITY + 2)
        .map(|_| installed.fork_managed_request_lane())
        .collect();
    for (index, lane) in lanes.iter().enumerate() {
        admit_atomic(lane, &format!("concurrent-{index}"), execution)
            .finalize(BridgeExecutionBasisTerminalDisposition::Completed)
            .unwrap();
    }
    drop(lanes);
    assert_eq!(installed.idle_request_lanes.idle_len(), IDLE_LANE_CAPACITY);
}
