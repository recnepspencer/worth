use std::collections::BTreeSet;

use worth_runtime_bridge::facade::BridgeRelationalRecipeScope;
use worth_signal::facade::{ChangedRegion, PartitionSubscription};

use super::{ViewChange, ViewDependency};

pub(super) fn subscriptions(dependencies: &BTreeSet<ViewDependency>) -> Vec<PartitionSubscription> {
    dependencies
        .iter()
        .map(|dependency| {
            use BridgeRelationalRecipeScope::{Adjacency, Aspect, Entity, Field};
            let scope = match dependency {
                ViewDependency::Entity(entity) => Entity(*entity),
                ViewDependency::Aspect(entity, aspect) => Aspect(*entity, aspect.clone()),
                ViewDependency::Field(entity, locator) => Field(
                    *entity,
                    locator.aspect().aspect_key().clone(),
                    locator.field_path().clone(),
                ),
                ViewDependency::Adjacency(entity, kind, direction) => {
                    Adjacency(*entity, *kind, *direction)
                }
            };
            scope.subscription()
        })
        .collect()
}

pub(super) fn changed_region(change: &ViewChange) -> ChangedRegion {
    change.changed_region()
}
