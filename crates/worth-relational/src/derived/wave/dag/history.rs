//! A head carries only canonical root images. Reverse search trees and
//! transaction-local unions never cross the checkpoint boundary.
use super::{field, rank_of, Arc, EntityId, Error, Footprint, FootprintIndex, RowSpace, Schema};
use crate::rows::{directory_key, DirectoryRow, LoggedWrite};
use std::collections::BTreeSet;

pub(crate) type Images = Vec<((EntityId, (u64, u64)), ((u8, Vec<u64>), Vec<EntityId>))>;

impl FootprintIndex {
    pub(crate) fn images(&self) -> Images {
        let mut out = Vec::with_capacity(self.by_id.len());
        let Ok(_) = self.by_id.visit(
            ..,
            |_| true,
            |&id, (cluster, rank, v)| {
                let extent = match v.extent() {
                    Footprint::All => (0, Vec::new()),
                    Footprint::Keys(keys) => (1, keys.clone()),
                    Footprint::Interval { low, high } => {
                        (2, vec![low.cast_unsigned(), high.cast_unsigned()])
                    }
                    Footprint::SpatialBox3D { min, max } => {
                        (3, min.iter().chain(max).map(|v| v.to_bits()).collect())
                    }
                };
                out.push(((id, (*cluster, *rank)), (extent, v.references().to_vec())));
            },
        );
        out
    }
    pub(crate) fn restore(images: Images) -> Result<Self, Error> {
        let mut index = Self::default();
        let mut previous = None;
        for ((id, (cluster, rank)), ((tag, values), refs)) in images {
            if previous.replace(id).is_some_and(|p| p >= id) {
                return Err(Error::Corrupt("footprint order"));
            }
            let extent = match (tag, values.as_slice()) {
                (0, []) => Footprint::All,
                (1, _) => Footprint::Keys(values),
                (2, [l, h]) if l.cast_signed() <= h.cast_signed() => Footprint::Interval {
                    low: l.cast_signed(),
                    high: h.cast_signed(),
                },
                (3, &[a, b, c, x, y, z]) => {
                    let min = [a, b, c].map(f64::from_bits);
                    let max = [x, y, z].map(f64::from_bits);
                    if min
                        .iter()
                        .zip(max)
                        .any(|(&l, h)| !l.is_finite() || !h.is_finite() || l > h)
                    {
                        return Err(Error::Corrupt("footprint box"));
                    }
                    Footprint::SpatialBox3D { min, max }
                }
                _ => return Err(Error::Corrupt("footprint image")),
            };
            index.put(id, (cluster, rank, Arc::new(extent.referencing(refs))));
        }
        Ok(index)
    }

    /// Replay and history moves have no live settlement to donate an index.
    /// Refresh only roots whose placement, precedence or projection changed.
    pub(crate) fn refresh(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        writes: &[LoggedWrite],
    ) -> Result<(), Error> {
        let mut ids = BTreeSet::new();
        for write in writes {
            let key = write.key;
            let id = key.entity();
            if key == directory_key(id)
                || key.bundled()
                    && (schema.rank_field(id.table()) == Some(key.aspect())
                        || schema
                            .footprint(id.table())
                            .is_some_and(|b| b.0 == key.aspect()))
            {
                ids.insert(id);
            }
        }
        for id in ids {
            self.remove(id);
            let Some(binding) = schema.footprint(id.table()) else {
                continue;
            };
            let Some(place) = rows.get(&directory_key(id))? else {
                continue;
            };
            let input = field(rows, id, binding.0)?;
            let posting = (binding.1)(input.as_deref().unwrap_or_default())?;
            self.put(
                id,
                (
                    DirectoryRow::decode(place.cell())?.cluster,
                    rank_of(schema, rows, id)?,
                    Arc::new(posting),
                ),
            );
        }
        Ok(())
    }
}
