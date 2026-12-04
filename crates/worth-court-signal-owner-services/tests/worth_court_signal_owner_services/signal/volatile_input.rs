use worth_execution::{CancellationToken, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_signal::facade::{
    Aspect, AspectVersion, ClockAdvanceRequest, ClockDomain, ClockTick, DependencyEdge,
    EvaluationContext, SignalError, SignalGraph, SignalRuntime, TemporalDuration,
    VolatileInputValue,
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
    assert!(runtime
        .take_volatile_input_wake(input, clock(8))
        .unwrap()
        .is_none());
}
