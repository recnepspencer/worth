pub(crate) use worth_query_testkit_certification::facade::certification::program_example_authority::temporal_integrity_reentry::*;

#[test]
fn temporal_reentry_decodes_the_example_integrity_refusal() {
    // The re-entry completes the intent with a lifecycle TemporalIntegrity
    // does not admit, so the commit boundary refuses it.
    let mut app = ExampleApplication::publish_completing("ready", "archived");
    let scope = super::product_workflow_support::adapters::request_scope();
    let actor = principal(&app, &scope);
    let branch = app.runtime.current_world();
    let mut port = app
        .runtime
        .with_host_advancement(|phase| {
            let selected = app.runtime.on_branch(branch).select(&phase).unwrap();
            let execution = phase
                .checked_execution_request_for(app.runtime.product_runtime())
                .unwrap();
            selected
                .conditional_clock(&execution, &app.conditional.clock)
                .unwrap()
        })
        .unwrap();
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    use worth_query_host::facade::primary_graph::{
        BackpressurePosture, BridgeLiveSubscriptionOptions, BridgeManagedSignalSubscriptionOptions,
        DeliveryCoalescing, ObservationPolicy,
    };
    let execution = ExecutionRequest::serial(&request);
    let signal_events = port
        .subscribe_signal(
            &execution,
            BridgeManagedSignalSubscriptionOptions {
                observation: ObservationPolicy::recomputed(),
                delivery: BridgeLiveSubscriptionOptions {
                    coalescing: DeliveryCoalescing::BoundedBatch(2),
                    backpressure: BackpressurePosture::DropOldest,
                },
            },
        )
        .unwrap();
    let observed = match port.observe(&execution) {
        Observation::Accepted(observed) => observed,
        Observation::Failed(cause) => panic!("conditional observation failed: {cause:?}"),
        _ => panic!("a fresh clock reading must be accepted"),
    };
    assert_eq!(observed.committed_operation_count(), 0);
    let [wake] = observed.execution_provenance() else {
        panic!(
            "one due wake must be evaluated: {:?}",
            observed.execution_provenance()
        );
    };
    assert_eq!(wake.signal_decision(), Some(SignalDecision::Eligible));
    let prior = wake
        .previous_temporal_value()
        .expect("Signal retained the prior settled value");
    assert!(prior.captured_at_tick().get() >= wake.due_coordinate());
    let signal_delivery = signal_events.read_one(&execution).unwrap().unwrap();
    let [signal] = signal_delivery.deliveries() else {
        panic!("one settled Signal transaction")
    };
    assert_eq!(signal.cause().previous_temporal_value(), Some(prior));
    signal_events
        .acknowledge(&execution, &signal_delivery)
        .unwrap();
    assert!(signal_events.read_one(&execution).unwrap().is_none());
    assert_eq!(wake.terminal(), Terminal::Failed, "{wake:?}");
    let Some(Cause::CustomInvariant(denial)) = wake.cause() else {
        panic!("the integrity refusal must be the wake's cause: {wake:?}")
    };
    assert_eq!(
        worth_query_host::facade::application_invariants::decode_invariant_fields::<
            TemporalIntegrityRefusalBinding,
        >(&denial),
        Ok(TemporalIntegrityRefusal::InvalidState {
            revision: Some(2),
            lifecycle: Some("archived".to_owned()),
        })
    );
    drop(port);
    // Nothing of the refused completion was published.
    let row = read_row(&app, branch, &actor, &scope);
    assert_eq!((row.revision, row.lifecycle.as_str()), (1, "active"));
    app.runtime.close_conditional_runtime().unwrap();
}
