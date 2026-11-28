use std::collections::BTreeSet;
use std::fmt::Write as _;

use worth_foundational::facade::{AspectKey, CanonicalFieldPath};
use worth_relational::facade::{
    history::{RelationalDescriptiveTouch as Touch, RelationalTouchAdjacencyDirection},
    identity::{EntityId, KindId},
    transactions::RecordRef,
};
use worth_signal::facade::{ChangedRegion, PartitionSubscription, ScopePath};

/// Native record coordinates lowered into the same Signal paths for read and change.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BridgeRelationalRecipeScope {
    Entity(EntityId),
    Aspect(EntityId, AspectKey),
    Field(EntityId, AspectKey, CanonicalFieldPath),
    Adjacency(EntityId, KindId, u8),
}

impl BridgeRelationalRecipeScope {
    pub fn subscription(&self) -> PartitionSubscription {
        match self {
            Self::Aspect(..) => PartitionSubscription::subtree(self.path()),
            _ => PartitionSubscription::exact(self.path()),
        }
    }

    pub fn changed_region(&self) -> ChangedRegion {
        match self {
            Self::Entity(_) | Self::Aspect(..) => ChangedRegion::subtree(self.path()),
            _ => ChangedRegion::exact(self.path()),
        }
    }

    fn path(&self) -> ScopePath {
        match self {
            Self::Entity(entity) => ScopePath::one(entity_segment(*entity)).expect("entity scope"),
            Self::Aspect(entity, aspect) => aspect_path(*entity, aspect),
            Self::Field(entity, aspect, path) => {
                let mut framed = String::from("field:");
                for field in path.fields() {
                    let field = field.as_str();
                    write!(framed, "{}:{field}", field.len()).expect("writing to a String");
                }
                aspect_path(*entity, aspect)
                    .with_segment(framed)
                    .expect("field scope")
            }
            Self::Adjacency(entity, kind, direction) => ScopePath::new([
                entity_segment(*entity),
                "adjacency".into(),
                kind.0.to_string(),
                direction.to_string(),
            ])
            .expect("adjacency scope"),
        }
    }
}

fn entity_segment(entity: EntityId) -> String {
    format!(
        "{}:{}:{}",
        entity.partition_id.0, entity.local_slot.0, entity.generation.0
    )
}

fn aspect_path(entity: EntityId, aspect: &AspectKey) -> ScopePath {
    ScopePath::new([
        entity_segment(entity),
        "aspect".into(),
        aspect.as_str().into(),
    ])
    .expect("aspect scope")
}

pub(super) fn changed_regions(touches: &[Touch]) -> Vec<ChangedRegion> {
    // Exact field changes already cover their enclosing aspect readers.
    let fields: BTreeSet<_> = touches
        .iter()
        .filter_map(|touch| match touch {
            Touch::FieldRevision {
                record: RecordRef::Entity(entity),
                aspect,
                ..
            } => Some((*entity, aspect)),
            _ => None,
        })
        .collect();
    touches
        .iter()
        .filter_map(|touch| {
            use BridgeRelationalRecipeScope::{Adjacency, Aspect, Entity, Field};
            let scope = match touch {
                Touch::EntityLifecycle { entity, .. } => Entity(*entity),
                Touch::AspectRevision {
                    record: RecordRef::Entity(entity),
                    aspect,
                } if !fields.contains(&(*entity, aspect)) => Aspect(*entity, aspect.clone()),
                Touch::FieldRevision {
                    record: RecordRef::Entity(entity),
                    aspect,
                    path,
                    ..
                } => Field(*entity, aspect.clone(), path.clone()),
                Touch::AdjacencyRevision {
                    kind,
                    anchor,
                    direction,
                } => Adjacency(
                    *anchor,
                    *kind,
                    match direction {
                        RelationalTouchAdjacencyDirection::Outgoing => 0,
                        RelationalTouchAdjacencyDirection::Incoming => 1,
                    },
                ),
                _ => return None,
            };
            Some(scope.changed_region())
        })
        .collect()
}
