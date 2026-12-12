//! One-hop reads share the walker's ordering, direction and disclosure rules.
use std::ops::RangeInclusive;
use worth_id::EntityId;

use super::FieldReader;
use crate::rows::{named, RowKey};
use crate::schema::WalkDirection;
use crate::walks::{adjacent, Adjacency, Walked};
use crate::Error;

impl Adjacency for FieldReader<'_> {
    type Fault = Error;

    fn admits(&mut self, entity: EntityId) -> Result<bool, Error> {
        Ok(self.disclosed_aspects(entity, &[])?.is_some())
    }

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        // Keep the entire directed range in the read set even at a zero limit.
        let mut identified = Vec::new();
        let visit = |key: &RowKey, half: &crate::rows::Cell| match named(half) {
            None => each(key.item()),
            Some(row) => identified.push((row, key.item())),
        };
        if self.committed {
            self.rows.scan_committed(range, visit)?;
        } else {
            self.rows.scan(range, visit)?;
        }
        for (row, endpoint) in identified {
            if self.admits(row)? {
                each(endpoint);
            }
        }
        Ok(())
    }
}

impl FieldReader<'_> {
    /// Reborrow the same tracked draft on its immutable opening rows.
    /// These observations fence publication but never stale within a wave.
    pub fn before(&mut self) -> Result<FieldReader<'_>, Error> {
        let prefix = self
            .prefix
            .as_mut()
            .ok_or(Error::Schema("basis outside ordered evaluation"))?;
        Ok(FieldReader {
            rows: prefix.basis,
            home: self.home,
            schema: self.schema,
            audience: self.audience,
            committed: true,
            prefix: None,
        })
    }

    /// Walk this prefix under the opening authority, including the attempt's own births.
    pub fn adjacent(
        &mut self,
        relation: (u32, WalkDirection),
        from: EntityId,
        rows: usize,
    ) -> Result<Walked, Error> {
        self.schema.relation(relation.0)?;
        adjacent(self, relation, from, rows)
    }
}
