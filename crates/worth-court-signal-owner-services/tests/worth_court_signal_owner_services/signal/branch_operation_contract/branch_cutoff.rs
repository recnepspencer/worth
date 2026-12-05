use worth_signal::facade::{
    Aspect, AspectVersion, DependencyEdge, NodeEvaluationResult, NodeState, SignalGraph,
    SignalRuntime, SignalRuntimePolicy,
};

#[test]
fn stable_branch_output_leaves_downstream_node_storage_shared() {
    const VALUE: Aspect = Aspect::new(0);
    let mut graph = SignalGraph::new();
    let inputs = [
        graph.node().output_identity().build(),
        graph.node().output_identity().build(),
    ];
    let chains = inputs.map(|input| {
        let mut previous = input;
        (0..99)
            .map(|_| {
                let next = graph.node().build();
                graph
                    .set_dependencies(next, [DependencyEdge::new(previous, VALUE)])
                    .unwrap();
                let edge = (next, previous);
                previous = next;
                edge
            })
            .collect::<Vec<_>>()
    });

    let serial = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(
            SignalRuntimePolicy::operational().serial_memory_bytes,
        ),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial);
    let mut runtime = SignalRuntime::build_for::<()>(graph);
    let services = runtime.owner_component_services().unwrap();
    let parent_branch = runtime.current_branch();
    let parent = runtime
        .observe_signal_branch_basis(parent_branch.clone())
        .unwrap();
    let initial = AspectVersion::from_updates([(VALUE, 1)]);
    let mut parent_artifacts = Vec::new();
    let parent = runtime
        .advance_signal_branch(execution, &mut (), &parent, |tx| {
            for input in inputs {
                tx.mark_changed(input, VALUE)?;
                tx.target(input).run(&|view| {
                    Ok(view.finish(
                        NodeEvaluationResult::from_version(initial).with_output_identity("old"),
                    ))
                })?;
            }
            for &(node, previous) in chains.iter().flatten() {
                tx.target(node).run(&|view| {
                    let version = view.read_aspect_version(previous, VALUE)?;
                    Ok(view.finish(NodeEvaluationResult::from_version(version)))
                })?;
            }
            let graph = tx.staged_graph();
            assert_eq!(graph.active_node_count(), 200);
            for &(node, _) in chains.iter().flatten() {
                let artifact = graph.observe().runtime_artifact_hot(node)?.unwrap();
                parent_artifacts.push(std::ptr::from_ref(artifact).addr());
            }
            Ok(())
        })
        .unwrap()
        .into_basis();

    let basis_port = services.basis_port();
    let before_fork = basis_port.owner_service_cost_snapshot().unwrap();
    let (_, branch) = runtime
        .fork_signal_branch("stable-cutoff", &parent)
        .unwrap()
        .into_parts();
    let after_fork = basis_port.owner_service_cost_snapshot().unwrap();
    assert_eq!(
        after_fork.forked_mutable_graph_nodes_copied(),
        before_fork.forked_mutable_graph_nodes_copied()
    );
    let branch = runtime
        .advance_signal_branch(execution, &mut (), &branch, |tx| {
            let recomputed_before = tx
                .staged_graph()
                .observe()
                .telemetry()
                .evaluation
                .nodes_recomputed;
            for input in inputs {
                tx.mark_changed(input, VALUE)?;
                tx.target(input).run(&|view| {
                    Ok(view.finish(
                        NodeEvaluationResult::from_version(AspectVersion::from_updates([(
                            VALUE, 2,
                        )]))
                        .with_output_identity("old"),
                    ))
                })?;
            }
            let graph = tx.staged_graph();
            let recomputed = graph.observe().telemetry().evaluation.nodes_recomputed;
            assert_eq!(recomputed - recomputed_before, 2);
            let mut shared = 0;
            for (&(node, _), parent_address) in chains.iter().flatten().zip(&parent_artifacts) {
                let artifact = graph.observe().runtime_artifact_hot(node)?.unwrap();
                assert_eq!(std::ptr::from_ref(artifact).addr(), *parent_address);
                assert_eq!(graph.get_state(node)?, NodeState::Clean);
                shared += 1;
            }
            assert_eq!(shared, 198);
            Ok(())
        })
        .unwrap()
        .into_basis();
    let current_parent = runtime.observe_signal_branch_basis(parent_branch).unwrap();
    assert_eq!(current_parent.observation(), parent.observation());

    let producer = inputs[0];
    let (dependent, _) = chains[0][0];
    runtime
        .advance_signal_branch(execution, &mut (), &branch, |tx| {
            tx.mark_changed(producer, VALUE)?;
            tx.target(producer).run(&|view| {
                Ok(view.finish(
                    NodeEvaluationResult::from_version(AspectVersion::from_updates([(VALUE, 3)]))
                        .with_output_identity("new"),
                ))
            })?;
            let graph = tx.staged_graph();
            assert_ne!(graph.get_state(dependent)?, NodeState::Clean);
            Ok(())
        })
        .unwrap();
}
