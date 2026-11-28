use std::collections::BTreeSet;
use std::fmt::Write as _;

use worth_foundational::facade::{AspectKey, CanonicalFieldPath};
use worth_relational::facade::identity::{EntityId, KindId};
use worth_signal::facade::{ChangedRegion, PartitionSubscription, ScopePath};

use super::{ViewChange, ViewDependency};

pub(super) fn subscriptions(dependencies: &BTreeSet<ViewDependency>) -> Vec<PartitionSubscription> {
    dependencies
        .iter()
        .map(|dependency| match dependency {
            ViewDependency::Entity(entity) => PartitionSubscription::exact(entity_path(*entity)),
            ViewDependency::Aspect(entity, aspect) => {
                PartitionSubscription::subtree(aspect_path(*entity, aspect))
            }
            ViewDependency::Field(entity, locator) => PartitionSubscription::exact(field_path(
                *entity,
                locator.aspect().aspect_key(),
                locator.field_path(),
            )),
            ViewDependency::Adjacency(entity, kind, direction) => {
                PartitionSubscription::exact(adjacency_path(*entity, *kind, *direction))
            }
        })
        .collect()
}

pub(super) fn changed_region(change: &ViewChange) -> ChangedRegion {
    match change {
        ViewChange::Entity(entity) => ChangedRegion::subtree(entity_path(*entity)),
        ViewChange::Aspect(entity, aspect) => ChangedRegion::subtree(aspect_path(*entity, aspect)),
        ViewChange::Field(entity, aspect, field) => {
            ChangedRegion::exact(field_path(*entity, aspect, field))
        }
        ViewChange::Adjacency(entity, kind, direction) => {
            ChangedRegion::exact(adjacency_path(*entity, *kind, *direction))
        }
    }
}

fn entity_segment(entity: EntityId) -> String {
    format!(
        "{}:{}:{}",
        entity.partition_id.0, entity.local_slot.0, entity.generation.0
    )
}

fn entity_path(entity: EntityId) -> ScopePath {
    ScopePath::one(entity_segment(entity)).expect("entity coordinates are nonempty")
}

fn aspect_path(entity: EntityId, aspect: &AspectKey) -> ScopePath {
    ScopePath::new([
        entity_segment(entity),
        "aspect".into(),
        aspect.as_str().into(),
    ])
    .expect("valid three-segment aspect scope")
}

fn field_path(entity: EntityId, aspect: &AspectKey, path: &CanonicalFieldPath) -> ScopePath {
    // A single framed segment keeps the complete canonical field path exact
    // even when the field path is deeper than Signal's bounded scope path.
    let mut framed = String::from("field:");
    for field in path.fields() {
        let field = field.as_str();
        write!(framed, "{}:{field}", field.len()).expect("writing to a String cannot fail");
    }
    aspect_path(entity, aspect)
        .with_segment(framed)
        .expect("valid field scope")
}

fn adjacency_path(entity: EntityId, kind: KindId, direction: u8) -> ScopePath {
    ScopePath::new([
        entity_segment(entity),
        "adjacency".into(),
        kind.0.to_string(),
        direction.to_string(),
    ])
    .expect("valid four-segment adjacency scope")
}
