use crate::data::temporal::ClockDomain;
use crate::facade::EvaluationRequestMode;
use worth_execution::{CancellationToken, SerialMemoryBudget, SerialRequest};

use super::*;

fn advance_to(tick: u64) -> ClockAdvanceRequest {
    ClockAdvanceRequest::new(ClockDomain::MonotonicExecution, ClockTick::new(tick))
}

#[test]
fn wake_publishes_staleness_at_the_scheduled_tick() {
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(
            crate::runtime_policy::SignalRuntimePolicy::operational().serial_memory_bytes,
        ),
        CancellationToken::new(),
        None,
    );
    let request = ExecutionRequest::serial(&serial);
    let mut graph = SignalGraph::new();
    let mut temporal = TemporalRuntimeState::default();
    let node = graph
        .node()
        .volatile_input(TemporalDuration::temporal_duration(15).unwrap());

    assert_eq!(
        observe_freshness(&graph, node).unwrap(),
        VolatileInputObservation::Absent
    );
    let wake = update(&mut graph, &mut temporal, &request, node, 7).unwrap();
    assert_eq!(wake.due_tick(), ClockTick::new(15));
    assert!(take_due(&mut graph, &mut temporal, node, advance_to(14))
        .unwrap()
        .is_none());
    assert_eq!(
        observe_freshness(&graph, node).unwrap(),
        VolatileInputObservation::Fresh {
            value: 7,
            observed_at: ClockTick::ZERO,
        }
    );
    let ready = take_due(&mut graph, &mut temporal, node, advance_to(16))
        .unwrap()
        .unwrap();
    assert_eq!(ready.id(), wake.id());
    assert_eq!(
        observe_freshness(&graph, node).unwrap(),
        VolatileInputObservation::Stale {
            last_value: 7,
            expired_at: ClockTick::new(15),
        }
    );
    assert!(take_due(&mut graph, &mut temporal, node, advance_to(16))
        .unwrap()
        .is_none());
    assert_eq!(
        observe_volatile_input(&graph, node).unwrap(),
        VolatileInputValue::Present(7)
    );
    assert!(temporal.retired_wakes.is_empty());
}

#[test]
fn duplicate_publication_reuses_the_same_revision_and_scheduled_wake() {
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(
            crate::runtime_policy::SignalRuntimePolicy::operational().serial_memory_bytes,
        ),
        CancellationToken::new(),
        None,
    );
    let request = ExecutionRequest::serial(&serial);
    let mut graph = SignalGraph::new();
    let mut temporal = TemporalRuntimeState::default();
    let node = graph
        .node()
        .volatile_input(TemporalDuration::temporal_duration(15).unwrap());
    let first = update(&mut graph, &mut temporal, &request, node, 7).unwrap();
    let version = graph.node_aspect_version(node).unwrap();
    let repeated = update(&mut graph, &mut temporal, &request, node, 7).unwrap();
    assert_eq!(repeated.id(), first.id());
    assert_eq!(graph.node_aspect_version(node).unwrap(), version);

    for tick in 1..80 {
        assert!(take_due(&mut graph, &mut temporal, node, advance_to(tick))
            .unwrap()
            .is_none());
        update(&mut graph, &mut temporal, &request, node, 7).unwrap();
    }
    assert_eq!(
        graph
            .node_aspect_version(node)
            .unwrap()
            .get(VOLATILE_INPUT_REVISION),
        version.get(VOLATILE_INPUT_REVISION)
    );
    assert_eq!(temporal.scheduled_wakes.len(), 1);
    assert!(temporal.retired_wakes.is_empty());
}

#[test]
fn equal_samples_skip_payload_reading_and_later_ticks_refresh_time_reading() {
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(
            crate::runtime_policy::SignalRuntimePolicy::operational().serial_memory_bytes,
        ),
        CancellationToken::new(),
        None,
    );
    let request = ExecutionRequest::serial(&serial);
    let mut graph = SignalGraph::new();
    let source = graph
        .node()
        .volatile_input(TemporalDuration::temporal_duration(15).unwrap());
    let payload_reader = graph.node().build();
    let time_reader = graph.node().build();
    let mut runtime: SignalRuntime<(), (), (), (), ()> =
        SignalRuntime::builder(graph).with_kernel_defaults().build();
    runtime.update_volatile_input(&request, source, 7).unwrap();

    let evaluate = |runtime: &mut SignalRuntime<(), (), (), (), ()>, reader| {
        let mut context = ();
        let mut tx = runtime.begin(request, &mut context);
        tx.evaluate_with_plan(
            reader,
            &|view| {
                let value = if view.node() == payload_reader {
                    match view.read_volatile_input(source)? {
                        VolatileInputValue::Present(value) => value,
                        VolatileInputValue::Absent => 0,
                    }
                } else {
                    match view.observe_volatile_input(source)? {
                        VolatileInputObservation::Fresh { observed_at, .. } => {
                            observed_at.get() + 1
                        }
                        _ => 0,
                    }
                };
                Ok(view.finish(AspectVersion::from_updates([(Aspect::new(0), value)])))
            },
            EvaluationRequestMode::Default,
        )
        .unwrap();
        tx.commit().unwrap().evaluation_summary.nodes_recomputed
    };

    assert_eq!(evaluate(&mut runtime, payload_reader), 1);
    assert_eq!(evaluate(&mut runtime, time_reader), 1);
    runtime.update_volatile_input(&request, source, 7).unwrap();
    assert_eq!(evaluate(&mut runtime, payload_reader), 0);
    assert_eq!(evaluate(&mut runtime, time_reader), 0);

    runtime
        .take_volatile_input_wake(source, advance_to(1))
        .unwrap();
    runtime.update_volatile_input(&request, source, 7).unwrap();
    assert_eq!(evaluate(&mut runtime, payload_reader), 0);
    assert_eq!(evaluate(&mut runtime, time_reader), 1);

    runtime.update_volatile_input(&request, source, 8).unwrap();
    assert_eq!(evaluate(&mut runtime, payload_reader), 1);
    assert_eq!(
        runtime
            .graph()
            .node_aspect_version(payload_reader)
            .unwrap()
            .get(Aspect::new(0)),
        8
    );
}
