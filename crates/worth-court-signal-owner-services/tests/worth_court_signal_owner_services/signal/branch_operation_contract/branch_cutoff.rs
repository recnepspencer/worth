use worth_signal::facade::{
    Aspect, AspectVersion, DependencyEdge, NodeEvaluationResult, NodeState, SignalGraph,
    SignalRuntime, SignalRuntimePolicy,
};

#[test]
fn stable_branch_output_leaves_downstream_node_storage_shared() {
    const VALUE: Aspect = Aspect::new(0);
    let mut graph = SignalGraph::new();
    let producer = graph.node().output_identity().build();
    let dependent = graph.node().build();
    graph
        .set_dependencies(dependent, [DependencyEdge::new(producer, VALUE)])
        .unwrap();

    let serial = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(
            SignalRuntimePolicy::operational().serial_memory_bytes,
        ),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial);
    let mut runtime = SignalRuntime::build_for::<()>(graph);
    let _services = runtime.owner_component_services().unwrap();
    let parent = runtime
        .observe_signal_branch_basis(runtime.current_branch())
        .unwrap();
    let initial = AspectVersion::from_updates([(VALUE, 1)]);
    let mut parent_artifact = None;
    let parent = runtime
        .advance_signal_branch(execution, &mut (), &parent, |tx| {
            tx.mark_changed(producer, VALUE)?;
            tx.target(dependent).run(&|view| {
                let result = if view.node() == producer {
                    NodeEvaluationResult::from_version(initial).with_output_identity("old")
                } else {
                    let version = view.read_aspect_version(producer, VALUE)?;
                    NodeEvaluationResult::from_version(version)
                };
                Ok(view.finish(result))
            })?;
            parent_artifact = tx
                .staged_graph()
                .observe()
                .runtime_artifact_hot(dependent)?
                .map(|artifact| std::ptr::from_ref(artifact).addr());
            Ok(())
        })
        .unwrap()
        .into_basis();
    let parent_artifact = parent_artifact.expect("dependent has a retained output");

    let (_, branch) = runtime
        .fork_signal_branch("stable-cutoff", &parent)
        .unwrap()
        .into_parts();
    let branch = runtime
        .advance_signal_branch(execution, &mut (), &branch, |tx| {
            let inherited = tx
                .staged_graph()
                .observe()
                .runtime_artifact_hot(dependent)?
                .unwrap();
            assert_eq!(std::ptr::from_ref(inherited).addr(), parent_artifact);
            tx.mark_changed(producer, VALUE)?;
            tx.target(producer).run(&|view| {
                Ok(view.finish(
                    NodeEvaluationResult::from_version(AspectVersion::from_updates([(VALUE, 2)]))
                        .with_output_identity("old"),
                ))
            })?;
            let graph = tx.staged_graph();
            let artifact = graph.observe().runtime_artifact_hot(dependent)?.unwrap();
            assert_eq!(std::ptr::from_ref(artifact).addr(), parent_artifact);
            assert_eq!(graph.get_state(dependent)?, NodeState::Clean);
            Ok(())
        })
        .unwrap()
        .into_basis();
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
