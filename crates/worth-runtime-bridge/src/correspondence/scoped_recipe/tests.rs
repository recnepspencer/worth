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

#[test]
fn retiring_a_key_removes_its_subscriptions_and_preserves_other_nodes() {
    let mut recipe = BridgeScopedRecipe::new().unwrap();
    let removed = ScopePath::one("removed").unwrap();
    let preserved = ScopePath::one("preserved").unwrap();
    let mut insert = |path: &ScopePath| {
        recipe
            .insert(
                vec![PartitionSubscription::exact(path.clone())],
                None,
                Arc::new(()),
            )
            .unwrap()
    };
    let old = insert(&removed);
    let kept: Vec<_> = (0..100).map(|_| insert(&preserved)).collect();
    let (prepared, _) = recipe
        .prepare([ChangedRegion::exact(removed.clone())], 1_000_000)
        .unwrap();
    assert!(prepared.targets(&old));

    let mut foreign = BridgeScopedRecipe::new().unwrap();
    assert!(foreign.remove_key(&old).is_err());
    let (added, edits) = observe_scoped_recipe_edits_for_test(|| {
        recipe.remove_key(&old).unwrap();
        let added_path = ScopePath::one("added").unwrap();
        recipe
            .insert(
                vec![PartitionSubscription::exact(added_path)],
                None,
                Arc::new(()),
            )
            .unwrap()
    });
    assert_eq!((edits.removed, edits.inserted, edits.settled), (1, 1, 0));
    recipe.apply(prepared).unwrap();
    assert!(!recipe.is_current(&old));
    assert!(recipe.is_current(&added));
    assert!(kept.iter().all(|key| recipe.is_current(key)));
    assert_eq!(
        recipe
            .with_graph(|state| Ok(state.graph.active_node_count()))
            .unwrap(),
        102
    );

    let (received, _) = recipe
        .prepare([ChangedRegion::exact(removed)], 1_000_000)
        .unwrap();
    assert!(!received.targets(&old));
    let (received, _) = recipe
        .prepare([ChangedRegion::exact(preserved)], 1_000_000)
        .unwrap();
    assert!(kept.iter().all(|key| received.targets(key)));
    recipe.apply(received).unwrap();
    assert!(kept.iter().all(|key| !recipe.is_current(key)));
    assert!(recipe.is_current(&added));
}
