//! How a region is stored. A checkpoint retains the exact contracted range
//! and the original corners: the grid cover is recomputed from them, since
//! grid coordinates alone lose edits inside one bin.
use crate::pages::{Incoming, Outgoing, PageCodec};
use crate::regions::{Extent, Lane, RowCover, RowRegion, RowRegions};
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::{Aabb, RegionCover};
use worth_value::{ColumnReader, ColumnWriter, Error, KeyRange, TypeFingerprint, WorthBinaryValue};

fn invalid() -> Error {
    Error::NonCanonical {
        reason: "invalid index region",
    }
}

impl WorthBinaryValue for Lane {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.index_lane", 1)
            .__derived_field("aspect", u32::FINGERPRINT)
            .__derived_field("owner", EntityId::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1 + u32::MIN_WIRE_BYTES;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Owner(aspect, owner) => {
                out.write_tag_u8(0);
                out.write(&aspect.get())?;
                out.write(owner)
            }
            Self::Global(aspect) => {
                out.write_tag_u8(1);
                out.write(&aspect.get())
            }
        }
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let tag = input.read_tag_u8()?;
        let aspect = SchemaAspectId::new(input.read()?);
        match tag {
            0 => Ok(Self::Owner(aspect, input.read()?)),
            1 => Ok(Self::Global(aspect)),
            _ => Err(invalid()),
        }
    }
}

impl WorthBinaryValue for RowRegion {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.index_read", 4)
            .__derived_field("lane", Lane::FINGERPRINT)
            .__derived_field("range", KeyRange::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = Lane::MIN_WIRE_BYTES + 2;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.lane)?;
        out.write(&self.limit)?;
        out.write(&self.predecessor.as_deref().copied())?;
        match &self.extent {
            Extent::Keys(low, high) => {
                out.write_tag_u8(0);
                out.write(low)?;
                out.write(high)
            }
            Extent::Point(point) => {
                out.write_tag_u8(1);
                out.write(point)
            }
            Extent::Gap(range) => {
                out.write_tag_u8(2);
                out.write(range)
            }
            Extent::First(range, predecessor, hit) => {
                out.write_tag_u8(3);
                out.write(range)?;
                out.write(predecessor)?;
                out.write(&hit.is_some())?;
                if let Some((key, id)) = hit.as_deref() {
                    out.write_opaque(key, KeyRange::MAX_KEY_BYTES)?;
                    out.write(id)?;
                }
                Ok(())
            }
            Extent::Box(corners, key) => {
                out.write_tag_u8(4);
                out.write_opaque(key, KeyRange::MAX_KEY_BYTES)?;
                out.write(corners)
            }
            Extent::Reduction(owner, key) => {
                out.write_tag_u8(5);
                out.write(owner)?;
                out.write_opaque(key, KeyRange::MAX_KEY_BYTES)
            }
            // Only an ordered edit asks for these, and it settles nothing.
            Extent::Every(_) | Extent::Any(_) | Extent::Grid(_) => Err(invalid()),
        }
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let (lane, limit) = (input.read()?, input.read()?);
        let predecessor: Option<EntityId> = input.read()?;
        let extent = match input.read_tag_u8()? {
            0 => Extent::Keys(input.read()?, input.read()?),
            1 => Extent::Point(input.read()?),
            2 => Extent::Gap(input.read()?),
            3 if predecessor.is_none() => {
                let range: KeyRange = input.read()?;
                let reverse = input.read()?;
                let hit = if input.read::<bool>()? {
                    let key = input.read_opaque(KeyRange::MAX_KEY_BYTES)?;
                    Some(Box::new((key, input.read()?)))
                } else {
                    None
                };
                if hit
                    .as_deref()
                    .is_some_and(|(key, _)| !range.ends_at(reverse, key))
                {
                    return Err(invalid());
                }
                Extent::First(range, reverse, hit)
            }
            5 if predecessor.is_none() && limit == u64::MAX && matches!(lane, Lane::Global(_)) => {
                Extent::Reduction(input.read()?, input.read_opaque(KeyRange::MAX_KEY_BYTES)?)
            }
            4 => {
                let key = input.read_opaque(KeyRange::MAX_KEY_BYTES)?;
                let bits: ([u64; 3], [u64; 3]) = input.read()?;
                let (low, high) = (bits.0.map(f64::from_bits), bits.1.map(f64::from_bits));
                Aabb::quantize(low, high).ok_or_else(invalid)?;
                Extent::Box(bits, key)
            }
            _ => return Err(invalid()),
        };
        Ok(Self {
            projected: crate::FieldSelection::Fields(Default::default()),
            lane,
            limit,
            predecessor: predecessor.map(Box::new),
            extent,
        })
    }
}

macro_rules! plain {
    ($($ty:ty),*) => {$(
        impl PageCodec for $ty {
            type Wire = Self;
            fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self, crate::Error> {
                Ok(self.clone())
            }
            fn unwire(wire: Self, _: &mut Incoming<'_>) -> Result<Self, crate::Error> {
                Ok(wire)
            }
        }
    )*};
}
plain!(RowRegion, Lane);

type Corners = ([u64; 3], [u64; 3]);

impl PageCodec for RegionCover<RowRegions> {
    type Wire = (
        ((Lane, Lane), u64),
        ((Vec<u8>, Option<Vec<u8>>), Option<Corners>),
    );
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, crate::Error> {
        let cover = self
            .get()
            .ok_or(crate::Error::Corrupt("empty region cover"))?;
        Ok((
            ((cover.first, cover.last), cover.limit),
            (
                (cover.low.clone(), cover.high.clone()),
                (cover.area).map(|(lo, hi)| (lo.map(f64::to_bits), hi.map(f64::to_bits))),
            ),
        ))
    }
    fn unwire(
        (((first, last), limit), ((low, high), area)): Self::Wire,
        _: &mut Incoming<'_>,
    ) -> Result<Self, crate::Error> {
        if first > last {
            return Err(crate::Error::Corrupt("invalid region lanes"));
        }
        Ok(Self::new(RowCover {
            first,
            last,
            limit,
            low,
            high,
            area: area.map(|(lo, hi)| (lo.map(f64::from_bits), hi.map(f64::from_bits))),
        }))
    }
}
