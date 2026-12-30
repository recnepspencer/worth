//! One-hop reads share the walker's ordering, direction and disclosure rules.
use super::FieldReader;
use crate::rows::{in_range, named, out_range};
use crate::schema::EdgeDirection;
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
        relation: (u32, EdgeDirection),
        from: EntityId,
        rows: usize,
    ) -> Result<Walked, Error> {
        self.schema.relation(relation.0)?;
        let range = match relation.1 {
            EdgeDirection::Out => out_range(from, relation.0),
            EdgeDirection::In => in_range(from, relation.0),
            EdgeDirection::Both => {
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

impl super::Tx {
    /// Follow the candidate's identified edges but never prune by
    /// provisional authored ranks.
    pub fn reaches(
        &mut self,
        plan: &crate::ReachPlan,
        from: EntityId,
        to: EntityId,
    ) -> Result<bool, Error> {
        self.follow_written_edges()?;
        let schema = self.schema.clone();
        let member = plan.rule(&schema, from, to)?.owner;
        let mut reader = self.field_reader()?;
        if reader.disclosed_aspects(from, &[])?.is_none()
            || reader.disclosed_aspects(to, &[])?.is_none()
        {
            return Ok(false);
        }
        if from == to {
            return Ok(true);
        }
        let owners = reader.adjacent((member, EdgeDirection::Out), from, 1)?;
        let Some(&(_, owner)) = owners.steps().first() else {
            return Ok(false);
        };
        let mut source = CandidateReach {
            reader,
            owner,
            member,
        };
        if !source.contains(to)? {
            return Ok(false);
        }
        plan.answer(plan.search(&schema, source, from, to, None)?)
    }
}

struct CandidateReach<'a> {
    reader: FieldReader<'a>,
    owner: EntityId,
    member: u32,
}

impl CandidateReach<'_> {
    fn contains(&mut self, id: EntityId) -> Result<bool, Error> {
        let key = crate::rows::out_key(id, self.member, self.owner);
        let Some(half) = self.reader.rows.get(&key)? else {
            return Ok(false);
        };
        match named(&half) {
            Some(edge) => Ok(self.reader.disclosed_aspects(edge, &[])?.is_some()),
            None => Ok(true),
        }
    }
}

impl crate::walks::ReachSource for CandidateReach<'_> {
    type Fault = Error;
    fn scan_visible(
        &mut self,
        range: &std::ops::RangeInclusive<crate::RowKey>,
        frontier: &mut crate::walks::Frontier,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        let mut scan = self.reader.rows.fork();
        let result = scan.scan_while(range, false, |key, half| {
            if let Some(edge) = named(half)
                && self.reader.disclosed_aspects(edge, &[])?.is_none()
            {
                return Ok(true);
            }
            let row = key.item();
            if self.reader.disclosed_aspects(row, &[])?.is_none() || !self.contains(row)? {
                return Ok(true);
            }
            Ok(frontier.visit(row, None, each))
        });
        self.reader.rows.adopt(scan.into_reads());
        result
    }
}
