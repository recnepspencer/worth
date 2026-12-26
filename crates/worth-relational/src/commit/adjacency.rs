//! One-hop reads share the walker's ordering, direction and disclosure rules.
use super::FieldReader;
use crate::rows::{in_range, named, out_range};
use crate::schema::WalkDirection;
use crate::walks::{WalkLimit, Walked};
use crate::Error;
use worth_id::EntityId;

impl FieldReader<'_> {
    /// Reborrow the same tracked draft on its immutable opening rows.
    /// These observations fence publication but never stale within a wave.
    pub fn before(&mut self) -> Result<FieldReader<'_>, Error> {
        let basis = self
            .prefix
            .as_mut()
            .and_then(|prefix| prefix.basis.as_deref_mut())
            .ok_or(Error::Schema("basis outside ordered evaluation"))?;
        Ok(FieldReader {
            rows: basis,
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
        let range = match relation.1 {
            WalkDirection::Out => out_range(from, relation.0),
            WalkDirection::In => in_range(from, relation.0),
            WalkDirection::Both => {
                return Err(Error::Schema("choose one ordered adjacency direction"))
            }
        };
        let mut walked = Walked::default();
        if self.disclosed_aspects(from, &[])?.is_none() {
            return Ok(walked);
        }
        let limit = WalkLimit::new(1, rows);
        // The directed range is keyed by endpoint. Read at most one
        // additional visible edge to decide truncation, even at zero.
        let mut scan = self.rows.fork();
        let result = scan.scan_while(&range, self.committed, |key, half| {
            if let Some(row) = named(half)
                && self.disclosed_aspects(row, &[])?.is_none()
            {
                return Ok(true);
            }
            if self.disclosed_aspects(key.item(), &[])?.is_none() {
                return Ok(true);
            }
            Ok(walked.take((1, key.item()), limit))
        });
        self.rows.adopt(scan.into_reads());
        result?;
        Ok(walked)
    }
}
