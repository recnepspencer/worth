//! Walks inside a write: the graph laws a relation opts into, and the
//! paths a scoped invariant follows, read the candidate through the draft,
//! so every adjacency range they walk is in the batch's read set and
//! re-proved at the writer fence. Every entity is admitted: a law judges
//! the whole graph, whoever writes.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use worth_id::EntityId;

use super::{breadth_first, Adjacency, Route, WalkDirection, WalkLimit, Walked};
use crate::rows::{Draft, RowKey};
use crate::Error;

/// Only intermediate hops repeat across subjects. An adjacency range's
/// first key includes its direction, entity and relation. The end is
/// always the last item of that same prefix.
#[derive(Default)]
pub(crate) struct PathMemo(BTreeMap<RowKey, Vec<EntityId>>);

struct Candidate<'a> {
    draft: &'a mut Draft,
    shared: Option<(EntityId, &'a mut PathMemo)>,
}

impl Adjacency for Candidate<'_> {
    type Fault = Error;

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        if let Some((root, memo)) = &mut self.shared
            && *root != range.start().entity()
        {
            if let Some(neighbors) = memo.0.get(range.start()) {
                neighbors.iter().copied().for_each(each);
                return Ok(());
            }
            let mut neighbors = Vec::new();
            self.draft.scan(range, |key, _| {
                neighbors.push(key.item());
                each(key.item());
            })?;
            memo.0.insert(*range.start(), neighbors);
            return Ok(());
        }
        self.draft.scan(range, |key, _| each(key.item()))
    }

    fn admits(&mut self, _: EntityId) -> Result<bool, Error> {
        Ok(true)
    }
}

/// The walk from `root` along `hops` over the candidate, every range
/// tracked, at most `rows` entities in all.
pub(crate) fn draft_path(
    draft: &mut Draft,
    hops: &[(u32, WalkDirection)],
    root: EntityId,
    rows: usize,
    memo: Option<&mut PathMemo>,
) -> Result<Walked, Error> {
    let bound = (WalkLimit::new(hops.len(), rows), None);
    let mut reader = Candidate {
        draft,
        shared: memo.map(|memo| (root, memo)),
    };
    breadth_first(&mut reader, Route::Path(hops), &[root], bound)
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
    let walked = breadth_first(
        &mut Candidate {
            draft,
            shared: None,
        },
        out,
        &[from],
        stop,
    )?;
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
    let walked = breadth_first(
        &mut Candidate {
            draft,
            shared: None,
        },
        both,
        &[start],
        bound,
    )?;
    Ok(!walked.truncated())
}
