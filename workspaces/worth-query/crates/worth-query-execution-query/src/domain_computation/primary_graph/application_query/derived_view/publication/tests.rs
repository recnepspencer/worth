use std::collections::BTreeSet;

use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, CanonicalFieldPath, FieldKey, LocatorAuthority,
};
use worth_relational::facade::identity::{EntityId, KindId, PartitionId};
use worth_runtime_bridge::facade::{BridgeScopedRecipe, BridgeScopedRecipeKey};

use super::ViewChange;
use crate::domain_computation::primary_graph::application_query::derived_view::{
    scope::{changed_region, subscriptions},
    ViewDependency,
};

fn entity(slot: u64) -> EntityId {
    EntityId::new(PartitionId::main(), slot, 1)
}

fn field(aspect: &AspectKey, name: &str) -> AspectFieldLocator {
    AspectFieldLocator::new(
        LocatorAuthority::Authoritative,
        aspect.clone(),
        CanonicalFieldPath::single(FieldKey::new(name).unwrap()),
    )
}

fn install(
    recipe: &mut BridgeScopedRecipe,
    dependency: ViewDependency,
) -> BridgeScopedRecipeKey<()> {
    let key = recipe
        .insert(
            subscriptions(&BTreeSet::from([dependency])),
            None,
            std::sync::Arc::new(()),
        )
        .unwrap();
    assert!(recipe.is_current(&key));
    key
}

fn invalidate(recipe: &mut BridgeScopedRecipe, changes: &[ViewChange]) {
    let (targets, _) = recipe
        .prepare(changes.iter().map(changed_region), 100_000)
        .unwrap();
    recipe.apply(targets).unwrap();
}

#[test]
fn exact_field_change_preserves_sibling_and_other_occurrence() {
    let aspect = AspectKey::new("frame").unwrap();
    let width = field(&aspect, "width");
    let height = field(&aspect, "height");
    let mut graph = BridgeScopedRecipe::new().unwrap();
    let exact = install(&mut graph, ViewDependency::Field(entity(2), width.clone()));
    let sibling = install(&mut graph, ViewDependency::Field(entity(2), height));
    let foreign = install(&mut graph, ViewDependency::Field(entity(3), width.clone()));
    let whole = install(
        &mut graph,
        ViewDependency::Aspect(entity(2), aspect.clone()),
    );
    let mutation = ViewChange::Field(entity(2), aspect, width.field_path().clone());
    assert!(graph.prepare([changed_region(&mutation)], 1).is_err());
    invalidate(&mut graph, &[mutation]);
    assert!(!graph.is_current(&exact));
    assert!(!graph.is_current(&whole));
    assert!(graph.is_current(&sibling));
    assert!(graph.is_current(&foreign));
}

#[test]
fn structural_changes_route_to_fields_and_exact_adjacency_directions() {
    let aspect = AspectKey::new("frame").unwrap();
    let kind = KindId::new(7);
    let mut graph = BridgeScopedRecipe::new().unwrap();
    let field = install(
        &mut graph,
        ViewDependency::Field(entity(2), field(&aspect, "width")),
    );
    let membership = install(&mut graph, ViewDependency::Adjacency(entity(1), kind, 0));
    let inbound = install(&mut graph, ViewDependency::Adjacency(entity(3), kind, 1));
    invalidate(&mut graph, &[ViewChange::Aspect(entity(2), aspect)]);
    assert!(!graph.is_current(&field));
    assert!(graph.is_current(&membership));
    assert!(graph.is_current(&inbound));
    invalidate(&mut graph, &[ViewChange::Adjacency(entity(3), kind, 0)]);
    assert!(graph.is_current(&inbound));
    invalidate(&mut graph, &[ViewChange::Entity(entity(3))]);
    assert!(!graph.is_current(&inbound));
    invalidate(&mut graph, &[ViewChange::Adjacency(entity(1), kind, 0)]);
    assert!(!graph.is_current(&membership));
}

#[test]
fn equivalent_refresh_replaces_the_observed_scope() {
    let mut graph = BridgeScopedRecipe::new().unwrap();
    let mut key = install(&mut graph, ViewDependency::Entity(entity(2)));
    let initial = std::sync::Arc::clone(key.retained_output());
    invalidate(&mut graph, &[ViewChange::Entity(entity(2))]);
    let carried = graph
        .settle(
            key.prepare_output(()),
            subscriptions(&BTreeSet::from([ViewDependency::Entity(entity(3))])),
        )
        .unwrap();
    assert!(std::sync::Arc::ptr_eq(&initial, &carried));
    assert!(graph.is_current(&key));
    invalidate(&mut graph, &[ViewChange::Entity(entity(2))]);
    assert!(graph.is_current(&key));
    invalidate(&mut graph, &[ViewChange::Entity(entity(3))]);
    assert!(!graph.is_current(&key));
}
