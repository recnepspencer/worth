//! One-hop reads share the walker's ordering, direction and disclosure rules.
use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use worth_id::EntityId;

use super::FieldReader;
use crate::rows::{named, RowKey};
use crate::schema::WalkDirection;
use crate::walks::{adjacent, Adjacency, Walked};
use crate::Error;

struct Prefix<'a, 'b> {
    reader: &'a mut FieldReader<'b>,
    created: &'a BTreeSet<EntityId>,
}

impl Adjacency for Prefix<'_, '_> {
    type Fault = Error;

    fn admits(&mut self, entity: EntityId) -> Result<bool, Error> {
        Ok(
            (self.created.contains(&entity) || self.reader.visible(entity)?)
                && self.reader.exists(entity)?,
        )
    }

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        // Keep the entire directed range in the read set even at a zero limit.
        let mut identified = Vec::new();
        self.reader
            .rows
            .scan(range, |key, half| match named(half) {
                None => each(key.item()),
                Some(row) => identified.push((row, key.item())),
            })?;
        for (row, endpoint) in identified {
            if self.admits(row)? {
                each(endpoint);
            }
        }
        Ok(())
    }
}

impl FieldReader<'_> {
    /// Walk this prefix under the opening authority, including the attempt's own births.
    pub fn adjacent(
        &mut self,
        relation: (u32, WalkDirection),
        from: EntityId,
        rows: usize,
        created: &BTreeSet<EntityId>,
    ) -> Result<Walked, Error> {
        self.schema.relation(relation.0)?;
        adjacent(
            &mut Prefix {
                reader: self,
                created,
            },
            relation,
            from,
            rows,
        )
    }
}
