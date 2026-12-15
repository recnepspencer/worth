//! Scheduling declarations for a ranked item. Coordinates are closed.
mod directory;
mod extent;
mod overlap;

pub use directory::{FootprintCover, FootprintWire};
pub use extent::{Bounds as FootprintBounds, Lane as FootprintLane};
pub use overlap::footprint_edges;

use crate::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};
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
    /// The same closed-coordinate contract applies to live projections
    /// and to images admitted from storage.
    pub fn validate(&self) -> Result<(), &'static str> {
        match self.extent() {
            Footprint::Interval { low, high } if low > high => Err("inverted footprint interval"),
            Footprint::SpatialBox3D { min, max }
                if min
                    .iter()
                    .zip(max)
                    .any(|(l, h)| !l.is_finite() || !h.is_finite() || l > h) =>
            {
                Err("invalid spatial footprint")
            }
            Footprint::Interval { .. }
            | Footprint::SpatialBox3D { .. }
            | Footprint::All
            | Footprint::Keys(_) => Ok(()),
        }
    }
    pub fn extent(&self) -> &Footprint {
        &self.extent
    }
    pub fn references(&self) -> &[EntityId] {
        &self.references
    }
}

impl WorthBinaryValue for RankedFootprint {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.ranked_footprint", 1);
    const MIN_WIRE_BYTES: usize = 1 + Vec::<EntityId>::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        self.validate().map_err(|what| Error::OutOfRange { what })?;
        match self.extent() {
            Footprint::All => out.write_tag_u8(0),
            Footprint::Keys(keys) => {
                out.write_tag_u8(1);
                out.write(keys)?;
            }
            Footprint::Interval { low, high } => {
                out.write_tag_u8(2);
                out.write(low)?;
                out.write(high)?;
            }
            Footprint::SpatialBox3D { min, max } => {
                out.write_tag_u8(3);
                out.write(&min.map(f64::to_bits))?;
                out.write(&max.map(f64::to_bits))?;
            }
        }
        out.write(&self.references)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let extent = match input.read_tag_u8()? {
            0 => Footprint::All,
            1 => Footprint::Keys(input.read()?),
            2 => Footprint::Interval {
                low: input.read()?,
                high: input.read()?,
            },
            3 => Footprint::SpatialBox3D {
                min: input.read::<[u64; 3]>()?.map(f64::from_bits),
                max: input.read::<[u64; 3]>()?.map(f64::from_bits),
            },
            _ => {
                return Err(Error::OutOfRange {
                    what: "footprint tag",
                })
            }
        };
        let image = Self {
            extent,
            references: input.read()?,
        };
        image
            .validate()
            .map_err(|what| Error::OutOfRange { what })?;
        Ok(image)
    }
}
