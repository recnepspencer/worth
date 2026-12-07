//! Retained allocation with live branches over the same immutable Signal graph.
use stats_alloc::{Region, StatsAlloc, INSTRUMENTED_SYSTEM};
use std::alloc::System;
use worth_execution::{ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_signal::facade::{
    branch::{validate_signal_branch_name, SignalOwnerCancellationSource},
    Aspect, DependencyEdge, NodeId, SignalGraph, SignalRuntime, SignalRuntimePolicy,
};

#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

#[test]
fn signal_owner_retains_branch_deltas_instead_of_full_graphs() {
    if crate::test_process::reexecute_isolated_test() {
        return;
    }
    let (small, _) = retained_after_edits(10);
    let (large, whole_graph) = retained_after_edits(100);
    assert!(small > 0);
    assert!(large <= 11 * small, "retained allocation per branch grew");
    assert!(
        2 * large < 100 * whole_graph,
        "retained branch deltas must cost less than half a graph per branch"
    );
}

fn retained_after_edits(count: usize) -> (usize, usize) {
    let graph_region = Region::new(&INSTRUMENTED_SYSTEM);
    let (graph, sources) = build_graph();
    let whole_graph = retained(&graph_region);
    let mut runtime = SignalRuntime::<(), (), (), (), ()>::builder(graph)
        .with_kernel_defaults()
        .build();
    let base = runtime
        .observe_signal_branch_basis(runtime.current_branch())
        .unwrap();
    let services = runtime.owner_component_services().unwrap();
    let mutation = services.mutation_port();
    let before = services.basis_port().owner_service_cost_snapshot().unwrap();
    let cancellation = SignalOwnerCancellationSource::new();
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(SignalRuntimePolicy::operational().serial_memory_bytes),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let mut forks = Vec::with_capacity(count);
    let branch_region = Region::new(&INSTRUMENTED_SYSTEM);
    for index in 0..count {
        let identity = validate_signal_branch_name(format!("retained-{index}")).unwrap();
        let (branch, basis) = mutation
            .fork_exact(identity, &base, &cancellation.token())
            .unwrap()
            .into_parts();
        let edited = mutation
            .advance_exact(
                execution,
                &basis,
                &mut (),
                &cancellation.token(),
                |transaction| {
                    for source in sources {
                        transaction.mark_changed(source, Aspect::new(1))?;
                    }
                    Ok(())
                },
            )
            .unwrap()
            .into_basis();
        forks.push((branch, edited));
    }
    let branch_bytes = retained(&branch_region);
    let after = services.basis_port().owner_service_cost_snapshot().unwrap();
    assert_eq!(
        after.forked_mutable_graph_nodes_copied(),
        before.forked_mutable_graph_nodes_copied()
    );
    eprintln!(
        "{count} live Signal branches retain {branch_bytes} bytes over a {whole_graph}-byte graph"
    );
    (branch_bytes, whole_graph)
}

fn build_graph() -> (SignalGraph, [NodeId; 2]) {
    let mut graph = SignalGraph::new();
    let nodes: Vec<_> = (0..200).map(|_| graph.create_node()).collect();
    let sources = [nodes[0], nodes[1]];
    graph
        .set_dependencies(
            nodes[2],
            sources.map(|source| DependencyEdge::new(source, Aspect::new(1))),
        )
        .unwrap();
    for pair in nodes[2..].windows(2) {
        graph
            .set_dependencies(pair[1], [DependencyEdge::new(pair[0], Aspect::new(1))])
            .unwrap();
    }
    (graph, sources)
}

fn retained(region: &Region<'_, System>) -> usize {
    let change = region.change();
    change.bytes_allocated - change.bytes_deallocated
}
