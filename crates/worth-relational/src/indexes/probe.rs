//! Read dependencies shared by queries, scoped laws and publication.
use crate::regions::{Extent, Lane, RowRegion};
use crate::schema::IndexQuery;
use worth_id::{EntityId, SchemaAspectId};

#[derive(Clone, Debug, PartialEq)]
pub enum IndexProbe {
    Selection {
        audience: Option<worth_authz::Audience>,
        lane: Lane,
        query: IndexQuery,
        seen: Vec<EntityId>,
    },
    Gap {
        lane: Lane,
        audience: Option<worth_authz::Audience>,
        range: super::KeyRange,
        seen: Vec<(Vec<u8>, EntityId)>,
    },
    Producer {
        region: RowRegion,
        seen: super::settlement::Observation,
    },
    Group {
        aspect: SchemaAspectId,
        owner: EntityId,
        bucket: i64,
        seen: (u64, i128),
    },
}

impl IndexProbe {
    /// The region the probe read, or none for an answer no region can
    /// describe, such as a group total.
    pub(crate) fn region(&self) -> Option<RowRegion> {
        let (lane, extent) = match self {
            Self::Producer { region, .. } => return Some(region.clone()),
            Self::Group { .. } => return None,
            Self::Gap { lane, range, .. } => (*lane, Extent::Gap(range.clone())),
            Self::Selection { lane, query, .. } => {
                let extent = match query {
                    IndexQuery::Exact(key) => Extent::Keys(key.clone(), key.clone()),
                    IndexQuery::Range(low, high) => Extent::Keys(low.clone(), high.clone()),
                    IndexQuery::All(keys) => Extent::Every(keys.clone()),
                    IndexQuery::Any(keys) => Extent::Any(keys.clone()),
                    IndexQuery::Stab(point) => Extent::Point(point.clone()),
                    IndexQuery::Spatial(area) => Extent::Grid(*area),
                    IndexQuery::Overlap(_, (low, high), key) => {
                        Extent::Box((low.map(f64::to_bits), high.map(f64::to_bits)), key.clone())
                    }
                    // A directional read is fenced as the gap it found.
                    IndexQuery::Neighbor { .. } => return None,
                };
                (*lane, extent)
            }
        };
        Some(RowRegion::whole(lane, extent))
    }
}
