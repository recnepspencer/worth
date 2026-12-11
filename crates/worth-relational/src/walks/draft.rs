//! Walks inside a write: the graph laws a relation opts into read the
//! candidate through the draft, so every adjacency range they walk is in
//! the batch's read set and re-proved at the writer fence. Every entity
//! is admitted: a law judges the whole graph, whoever writes.

use std::ops::RangeInclusive;

use worth_id::EntityId;

use super::{breadth_first, Adjacency, WalkDirection, WalkLimit};
use crate::rows::{Draft, RowKey};
use crate::Error;

struct Candidate<'a>(&'a mut Draft);

impl Adjacency for Candidate<'_> {
    type Fault = Error;

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        self.0.scan(range, |key, _| each(key.item()))
    }

    fn admits(&mut self, _: EntityId) -> Result<bool, Error> {
        Ok(true)
    }
}

/// Whether `to` is reachable from `from` along `relation`'s edges in the
/// candidate.
pub(crate) fn draft_reaches(
    draft: &mut Draft,
    relation: u32,
    (from, to): (EntityId, EntityId),
) -> Result<bool, Error> {
    let out = (relation, WalkDirection::Out);
    let stop = (WalkLimit::UNBOUNDED, Some(to));
    let walked = breadth_first(&mut Candidate(draft), out, &[from], stop)?;
    Ok(walked.steps().iter().any(|(_, entity)| *entity == to))
}

/// Whether the component `start` belongs to under `relation`, followed in
/// both directions, holds at most `limit` entities in the candidate.
pub(crate) fn draft_orbit_within(
    draft: &mut Draft,
    relation: u32,
    start: EntityId,
    limit: u64,
) -> Result<bool, Error> {
    let rows = usize::try_from(limit).unwrap_or(usize::MAX);
    let both = (relation, WalkDirection::Both);
    let bound = (WalkLimit::new(usize::MAX, rows), None);
    let walked = breadth_first(&mut Candidate(draft), both, &[start], bound)?;
    Ok(!walked.truncated())
}
