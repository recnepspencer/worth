//! Scheduling declarations for a ranked item. Coordinates are closed.
use worth_id::EntityId;

#[derive(Clone, Debug, PartialEq)]
pub enum Footprint {
    SpatialBox3D { min: [f64; 3], max: [f64; 3] },
    Interval { low: i64, high: i64 },
    Keys(Vec<u64>),
    All,
}

/// A conservative extent plus references to earlier ranked roots.
#[derive(Clone, Debug, PartialEq)]
pub struct RankedFootprint {
    extent: Footprint,
    references: Vec<EntityId>,
}

impl Footprint {
    pub fn referencing(self, references: impl IntoIterator<Item = EntityId>) -> RankedFootprint {
        RankedFootprint {
            extent: self,
            references: references.into_iter().collect(),
        }
    }
}

impl From<Footprint> for RankedFootprint {
    fn from(extent: Footprint) -> Self {
        extent.referencing([])
    }
}

impl RankedFootprint {
    pub fn extent(&self) -> &Footprint {
        &self.extent
    }
    pub fn references(&self) -> &[EntityId] {
        &self.references
    }
}
