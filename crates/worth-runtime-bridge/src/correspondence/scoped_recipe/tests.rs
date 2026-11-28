use worth_signal::facade::ScopePath;

use super::*;

#[test]
fn equal_output_leaves_a_signal_consumer_current() {
    let mut recipe = BridgeScopedRecipe::new().unwrap();
    let scope = ScopePath::one("account").unwrap();
    let subscriptions = || vec![PartitionSubscription::exact(scope.clone())];
    let mut key = recipe.insert(subscriptions(), None, Arc::new(10)).unwrap();
    let downstream = recipe
        .with_graph(|state| {
            let downstream = state
                .graph
                .node()
                .reads_aspects(AspectMask::from_aspect(OUTPUT))
                .produces_aspects(AspectMask::from_aspect(OUTPUT))
                .build();
            state.graph.publish_observed_projection(
                downstream,
                [DependencyEdge::new(key.node, OUTPUT)],
                AspectVersion::default().with(OUTPUT, 1),
            )?;
            Ok(downstream)
        })
        .unwrap();
    let update = |recipe: &mut BridgeScopedRecipe, key: &mut BridgeScopedRecipeKey<_>, value| {
        let (prepared, _) = recipe
            .prepare([ChangedRegion::exact(scope.clone())], 4096)
            .unwrap();
        assert!(prepared.targets(key));
        recipe.apply(prepared).unwrap();
        recipe
            .settle(key.prepare_output(value), subscriptions())
            .unwrap();
        recipe
            .with_graph(|state| state.graph.get_state(downstream))
            .unwrap()
    };
    assert_eq!(update(&mut recipe, &mut key, 10), NodeState::Clean);
    assert_ne!(update(&mut recipe, &mut key, 11), NodeState::Clean);
}
