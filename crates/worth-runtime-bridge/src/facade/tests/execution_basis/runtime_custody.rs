use super::*;
use crate::facade::BridgeExecutionBasisLifecycleSignalStatus;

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
    let _recipe = lane
        .register_signal_recipe(worth_signal::facade::runtime::Recipe::new(
            "drop-probe",
            (),
            |_: &mut worth_signal::facade::EvaluationContext<'_, ()>| {
                Ok::<_, worth_signal::facade::SignalError>(
                    worth_signal::facade::AspectVersion::from_updates([]),
                )
            },
        ))
        .unwrap();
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
