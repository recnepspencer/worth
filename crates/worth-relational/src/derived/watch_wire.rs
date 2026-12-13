//! A checkpoint retains the exact contracted range and the original
//! floating point corners. Grid coordinates alone lose within-bin edits.
use crate::indexes::{Extent, KeyRange, Watch};
use std::ops::Bound;
use worth_id::SchemaAspectId;
use worth_ptree::Aabb;
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};

fn endpoint(b: &Bound<Vec<u8>>) -> Option<(bool, Vec<u8>)> {
    match b {
        Bound::Unbounded => None,
        Bound::Included(k) => Some((true, k.clone())),
        Bound::Excluded(k) => Some((false, k.clone())),
    }
}
fn bound(value: Option<(bool, Vec<u8>)>) -> Bound<Vec<u8>> {
    match value {
        None => Bound::Unbounded,
        Some((true, k)) => Bound::Included(k),
        Some((false, k)) => Bound::Excluded(k),
    }
}
impl WorthBinaryValue for Watch {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.index_read", 1);
    const MIN_WIRE_BYTES: usize = 1;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&(self.owner, (self.aspect.get(), self.limit)))?;
        match &self.extent {
            Extent::Point(p) => {
                out.write_tag_u8(0);
                out.write(p)
            }
            Extent::Gap(range) => {
                out.write_tag_u8(1);
                out.write(&(endpoint(&range.low), endpoint(&range.high)))
            }
            Extent::Box(grid, (lo, hi)) => {
                out.write_tag_u8(2);
                for n in grid.min().into_iter().chain(grid.max()) {
                    out.write(&n)?;
                }
                for n in lo.iter().chain(hi) {
                    out.write(n)?;
                }
                Ok(())
            }
        }
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let (owner, (aspect, limit)) = input.read()?;
        let invalid = || Error::NonCanonical {
            reason: "invalid producer probe",
        };
        let extent = match input.read_tag_u8()? {
            0 => Extent::Point(input.read()?),
            1 => {
                let (low, high) = input.read()?;
                Extent::Gap(KeyRange {
                    low: bound(low),
                    high: bound(high),
                })
            }
            2 => {
                let mut grid = || Ok::<_, Error>([input.read()?, input.read()?, input.read()?]);
                let area = Aabb::new(grid()?, grid()?).map_err(|_| invalid())?;
                let mut exact = || Ok::<_, Error>([input.read()?, input.read()?, input.read()?]);
                Extent::Box(area, (exact()?, exact()?))
            }
            _ => return Err(invalid()),
        };
        Ok(Self {
            owner,
            aspect: SchemaAspectId::new(aspect),
            limit,
            extent,
        })
    }
}

impl crate::pages::PageCodec for Watch {
    type Wire = Self;
    fn wire(&self, _: &mut crate::pages::Outgoing<'_>) -> Result<Self, crate::Error> {
        Ok(self.clone())
    }
    fn unwire(wire: Self, _: &mut crate::pages::Incoming<'_>) -> Result<Self, crate::Error> {
        Ok(wire)
    }
}
