//! A checkpoint retains the exact contracted range and the original
//! floating point corners. Grid coordinates alone lose within-bin edits.
use crate::indexes::{Extent, KeyRange, Watch};
use worth_id::SchemaAspectId;
use worth_ptree::Aabb;
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};

impl WorthBinaryValue for Watch {
    // Tags 0–4 keep their v14 payloads. Add ranges (5) and a scoped prefix (6).
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.index_read", 2)
            .__derived_field("range", KeyRange::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&(self.owner, (self.aspect.get(), self.limit)))?;
        if let Some(root) = self.predecessor {
            out.write_tag_u8(6);
            out.write(&root)?;
        }
        match &self.extent {
            Extent::Keys(lo, hi) => {
                out.write_tag_u8(5);
                out.write(lo)?;
                out.write(hi)
            }
            Extent::Point(p) => {
                out.write_tag_u8(0);
                out.write(p)
            }
            Extent::Gap(range) => {
                out.write_tag_u8(1);
                out.write(range)
            }
            Extent::Box(grid, bits, key) => {
                out.write_tag_u8(if key.is_empty() { 2 } else { 4 });
                out.write(&(grid.min(), grid.max()))?;
                out.write(bits)?;
                if !key.is_empty() {
                    out.write_opaque(key, KeyRange::MAX_KEY_BYTES)?;
                }
                Ok(())
            }
            Extent::First(range, predecessor, hit) => {
                out.write_tag_u8(3);
                out.write(range)?;
                out.write(predecessor)?;
                out.write(&hit.is_some())?;
                if let Some((key, id)) = hit {
                    out.write_opaque(key, KeyRange::MAX_KEY_BYTES)?;
                    out.write(id)?;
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
        let (tag, predecessor) = match input.read_tag_u8()? {
            6 => {
                let id = input.read()?;
                (input.read_tag_u8()?, Some(id))
            }
            tag => (tag, None),
        };
        let extent = match tag {
            5 => Extent::Keys(input.read()?, input.read()?),
            0 => Extent::Point(input.read()?),
            1 => Extent::Gap(input.read()?),
            tag @ (2 | 4) => {
                let (lo, hi) = input.read()?;
                let grid = Aabb::new(lo, hi).map_err(|_| invalid())?;
                let bits = input.read()?;
                let key = if tag == 2 {
                    Vec::new()
                } else {
                    input.read_opaque(KeyRange::MAX_KEY_BYTES)?
                };
                if tag == 4 && key.is_empty() {
                    return Err(invalid());
                }
                Extent::Box(grid, bits, key)
            }
            3 if predecessor.is_none() => {
                let range: KeyRange = input.read()?;
                let predecessor = input.read()?;
                let hit = if input.read::<bool>()? {
                    Some((input.read_opaque(KeyRange::MAX_KEY_BYTES)?, input.read()?))
                } else {
                    None
                };
                if hit
                    .as_ref()
                    .is_some_and(|(key, _)| !range.ends_at(predecessor, key))
                {
                    return Err(invalid());
                }
                Extent::First(range, predecessor, hit)
            }
            _ => return Err(invalid()),
        };
        Ok(Self {
            owner,
            predecessor,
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
