//! Canonical stage directory and extent keys. Tree references themselves
//! are consumed by the page store alongside this column.
use super::{
    extent::{Bounds, Lane},
    EntityId,
};
use crate::{ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue};
type Axis = [u64; 3];
type LaneWire = (u8, (u64, Option<EntityId>));
type Partition = (u64, Lane);
pub type FootprintCover = ((Partition, Partition), ((u64, u64), Bounds));
type Roots = (Option<(u64, u64)>, Option<(u64, FootprintCover)>);

// v2-guard: plain-data
pub struct FootprintWire {
    pub binding: [u8; 32],
    pub layers: Vec<(u16, Roots)>,
}

impl FootprintWire {
    // Preserve the single authored tree pair byte for byte. The extended
    // header carries the complete, strictly increasing stage directory.
    pub fn tag(&self) -> u8 {
        if matches!(self.layers.as_slice(), [(0, _)]) {
            8
        } else {
            16
        }
    }

    fn seal(&self) -> Result<[u8; 32], ValueError> {
        let bytes = crate::encode_column(&self.layers)?;
        Ok(worth_id::derive(
            worth_id::Domain::Declarations,
            &[b"footprint-stages-v1", &self.binding, bytes.as_bytes()],
        ))
    }

    pub fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.binding)?;
        if let [(0, roots)] = self.layers.as_slice() {
            out.write(roots)
        } else {
            out.write(&self.layers)?;
            out.write(&self.seal()?)
        }
    }

    pub fn decode(tag: u8, input: &mut ColumnReader<'_>) -> Result<Option<Self>, ValueError> {
        if tag == 0 {
            return Ok(None);
        }
        let binding = input.read()?;
        let layers = if tag == 8 {
            vec![(0, input.read()?)]
        } else {
            input.read()?
        };
        let image = Self { binding, layers };
        let mut previous = None;
        for &(stage, ref roots) in &image.layers {
            if previous.replace(stage).is_some_and(|s| s >= stage)
                || !matches!(roots, (Some((n,count)), Some((m,_))) if *n != 0 && n == count && m >= n)
            {
                return Err(ValueError::OutOfRange {
                    what: "footprint roots",
                });
            }
        }
        if image.layers.is_empty()
            || tag != image.tag()
            || (tag == 16 && input.read::<[u8; 32]>()? != image.seal()?)
        {
            return Err(ValueError::OutOfRange {
                what: "footprint stages",
            });
        }
        Ok(Some(image))
    }
}

impl WorthBinaryValue for Lane {
    const FINGERPRINT: TypeFingerprint = LaneWire::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = LaneWire::MIN_WIRE_BYTES;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        let wire: LaneWire = match *self {
            Self::Population => (0, (0, None)),
            Self::Barrier => (1, (0, None)),
            Self::Key(key) => (2, (key, None)),
            Self::Reader(id) => (3, (0, Some(id))),
            Self::Interval => (4, (0, None)),
            Self::Spatial => (5, (0, None)),
            Self::Member(id) => (6, (0, Some(id))),
        };
        wire.encode(out)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        match LaneWire::decode(input)? {
            (0, (0, None)) => Ok(Self::Population),
            (1, (0, None)) => Ok(Self::Barrier),
            (2, (key, None)) => Ok(Self::Key(key)),
            (3, (0, Some(id))) => Ok(Self::Reader(id)),
            (4, (0, None)) => Ok(Self::Interval),
            (5, (0, None)) => Ok(Self::Spatial),
            (6, (0, Some(id))) => Ok(Self::Member(id)),
            _ => Err(ValueError::OutOfRange {
                what: "footprint lane",
            }),
        }
    }
}

impl WorthBinaryValue for Bounds {
    const FINGERPRINT: TypeFingerprint = <(Axis, Axis)>::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = <(Axis, Axis)>::MIN_WIRE_BYTES;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        (self.low, self.high).encode(out)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let (low, high) = <(Axis, Axis)>::decode(input)?;
        if low.iter().zip(high).any(|(&l, h)| l > h) {
            return Err(ValueError::OutOfRange {
                what: "footprint bounds",
            });
        }
        Ok(Self { low, high })
    }
}
