//! Read dependencies shared by queries, scoped laws and publication.
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum IndexProbe {
    Spatial(SpatialProbe),
    Group {
        aspect: SchemaAspectId,
        owner: EntityId,
        bucket: i64,
        seen: (u64, i128),
    },
}

/// One spatial query and what the head the action began on answered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpatialProbe {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) query: Aabb,
    pub(crate) seen: Vec<EntityId>,
}
