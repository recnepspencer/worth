use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use worth_execution::{CancellationToken, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_signal::facade::{
    Aspect, AspectVersion, ClockAdvanceRequest, ClockDomain, ClockTick, DependencyEdge,
    EvaluationContext, SignalError, SignalGraph, SignalRuntime, TemporalDuration,
    VolatileInputObservation, VolatileInputValue,
};

const VALUE: Aspect = Aspect::new(0);

#[test]
fn volatile_sample_invalidates_a_diamond_and_replaces_its_freshness_wake() {
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(8 << 20)),
        CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let mut graph = SignalGraph::new();
    let input = graph
        .node()
        .volatile_input(TemporalDuration::temporal_duration(5).unwrap());
    let left = graph.node().build();
    let right = graph.node().build();
    let joined = graph.node().build();
    for node in [left, right] {
        graph
            .set_dependencies(node, [DependencyEdge::new(input, VALUE)])
            .unwrap();
    }
    graph
        .set_dependencies(
            joined,
            [
                DependencyEdge::new(left, VALUE),
                DependencyEdge::new(right, VALUE),
            ],
        )
        .unwrap();
    let mut runtime = SignalRuntime::<(), (), (), (), ()>::build_for::<()>(graph);
    let evaluate = |ctx: &mut EvaluationContext<'_, ()>| -> Result<_, SignalError> {
        let result = if ctx.node() == joined {
            let left = ctx.read(left, VALUE)?;
            let right = ctx.read(right, VALUE)?;
            assert_eq!(left, right, "the join observed a partial update");
            left + right
        } else {
            assert!(ctx.node() == left || ctx.node() == right);
            match ctx.read_volatile_input(input)? {
                VolatileInputValue::Absent => 1,
                VolatileInputValue::Present(sample) => sample + 2,
            }
        };
        Ok(AspectVersion::from_updates([(VALUE, result)]))
    };

    assert_eq!(runtime.read(joined, &(), &evaluate).unwrap().get(VALUE), 2);
    let clock =
        |tick| ClockAdvanceRequest::new(ClockDomain::MonotonicExecution, ClockTick::new(tick));
    let before = runtime
        .observe_signal_branch_basis(runtime.current_branch())
        .unwrap();
    let first = runtime.update_volatile_input(&execution, input, 7).unwrap();
    let after = runtime
        .observe_signal_branch_basis(runtime.current_branch())
        .unwrap();
    assert!(after.observation().compare(before.observation()).is_ok());
    assert_eq!(runtime.read(joined, &(), &evaluate).unwrap().get(VALUE), 18);
    assert!(runtime
        .take_volatile_input_wake(input, clock(3))
        .unwrap()
        .is_none());
    let second = runtime
        .update_volatile_input(&execution, input, 11)
        .unwrap();
    assert_ne!(second.id(), first.id());
    assert_eq!(runtime.read(joined, &(), &evaluate).unwrap().get(VALUE), 26);
    assert!(runtime
        .take_volatile_input_wake(input, clock(5))
        .unwrap()
        .is_none());
    let wake = runtime
        .take_volatile_input_wake(input, clock(8))
        .unwrap()
        .unwrap();
    assert_eq!(wake.id(), second.id());
    assert_eq!(runtime.temporal_wake_summary().retired_count(), 0);
    assert!(runtime
        .take_volatile_input_wake(input, clock(8))
        .unwrap()
        .is_none());
}

#[test]
fn equal_samples_skip_payload_reading_and_later_ticks_refresh_time_reading() {
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(8 << 20)),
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
    let mut runtime = SignalRuntime::<(), (), (), (), ()>::build_for::<()>(graph);
    runtime.update_volatile_input(&request, source, 7).unwrap();

    let runs = AtomicUsize::new(0);
    let last_observation = Mutex::new(VolatileInputObservation::Absent);
    let evaluator = |view: &mut EvaluationContext<'_, ()>| -> Result<_, SignalError> {
        runs.fetch_add(1, Ordering::Relaxed);
        let value = if view.node() == payload_reader {
            match view.read_volatile_input(source)? {
                VolatileInputValue::Present(value) => value,
                VolatileInputValue::Absent => 0,
            }
        } else {
            let observation = view.observe_volatile_input(source)?;
            *last_observation.lock().unwrap() = observation;
            match observation {
                VolatileInputObservation::Fresh { observed_at, .. } => observed_at.get() + 1,
                _ => 0,
            }
        };
        Ok(AspectVersion::from_updates([(VALUE, value)]))
    };
    let evaluate = |runtime: &mut SignalRuntime<(), (), (), (), ()>, reader| {
        runs.store(0, Ordering::Relaxed);
        let output = runtime.read(reader, &(), &evaluator).unwrap();
        (runs.load(Ordering::Relaxed), output.get(VALUE))
    };
    let advance_to =
        |tick| ClockAdvanceRequest::new(ClockDomain::MonotonicExecution, ClockTick::new(tick));

    assert_eq!(evaluate(&mut runtime, payload_reader), (1, 7));
    assert_eq!(evaluate(&mut runtime, time_reader), (1, 1));
    runtime.update_volatile_input(&request, source, 7).unwrap();
    assert_eq!(evaluate(&mut runtime, payload_reader), (0, 7));
    assert_eq!(evaluate(&mut runtime, time_reader), (0, 1));

    runtime
        .take_volatile_input_wake(source, advance_to(1))
        .unwrap();
    runtime.update_volatile_input(&request, source, 7).unwrap();
    assert_eq!(evaluate(&mut runtime, payload_reader), (0, 7));
    assert_eq!(evaluate(&mut runtime, time_reader), (1, 2));

    for tick in 2..80 {
        assert!(runtime
            .take_volatile_input_wake(source, advance_to(tick))
            .unwrap()
            .is_none());
        runtime.update_volatile_input(&request, source, 7).unwrap();
    }
    let queued = runtime.temporal_wake_summary();
    assert_eq!(queued.scheduled_count(), 1);
    assert_eq!(queued.retired_count(), 0);

    runtime.update_volatile_input(&request, source, 8).unwrap();
    assert_eq!(evaluate(&mut runtime, payload_reader), (1, 8));
    assert!(runtime
        .take_volatile_input_wake(source, advance_to(95))
        .unwrap()
        .is_some());
    assert_eq!(evaluate(&mut runtime, payload_reader), (0, 8));
    assert_eq!(evaluate(&mut runtime, time_reader), (1, 0));
    assert_eq!(
        *last_observation.lock().unwrap(),
        VolatileInputObservation::Stale {
            last_value: 8,
            expired_at: ClockTick::new(94)
        }
    );
    assert_eq!(runtime.temporal_wake_summary().retired_count(), 0);
}
