use worth_signal::facade::{RunMode, ScopePath};

use super::*;

#[test]
fn equal_keyed_output_leaves_a_signal_consumer_current() {
    let mut graph = BridgeScopedRecipe::new().unwrap();
    let scope = ScopePath::one("account").unwrap();
    let subscriptions = || vec![PartitionSubscription::exact(scope.clone())];
    let mut key = graph.insert(subscriptions(), None, Arc::new(10)).unwrap();
    let downstream = graph
        .runtime
        .graph_mut()
        .node()
        .reads_aspects(AspectMask::from_aspect(OUTPUT))
        .produces_aspects(AspectMask::from_aspect(OUTPUT))
        .build();
    graph
        .runtime
        .evaluate_with_plan(
            downstream,
            &(),
            &|ctx| {
                let consumed = ctx.read(key.node, OUTPUT)?;
                Ok(AspectVersion::default().with(OUTPUT, consumed))
            },
            RunMode::ForceOnDemand,
        )
        .unwrap();
    let update = |graph: &mut BridgeScopedRecipe, key: &mut BridgeScopedRecipeKey<_>, value| {
        let (prepared, _) = graph
            .prepare([ChangedRegion::exact(scope.clone())], 4096)
            .unwrap();
        assert!(prepared.targets(key));
        graph.apply(prepared).unwrap();
        graph
            .settle(key.prepare_output(value), subscriptions())
            .unwrap();
        graph.runtime.graph().get_state(downstream).unwrap()
    };
    assert_eq!(update(&mut graph, &mut key, 10), NodeState::Clean);
    assert_ne!(update(&mut graph, &mut key, 11), NodeState::Clean);
}
