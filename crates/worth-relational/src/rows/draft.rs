//! A candidate that remembers what it read. Every point read records the
//! version its base held, and every range read records the range's count
//! and newest stamp, so the writer fence can prove later, without re-running
//! the action, that nothing it depended on changed.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use worth_id::Stamp;

use super::candidate::RowCandidate;
use super::cell::Cell;
use super::key::RowKey;
use super::space::{RangeStamp, RowChange, RowSpace};

/// What a draft depended on.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReadSet {
    points: BTreeMap<RowKey, Option<Stamp>>,
    ranges: BTreeMap<(RowKey, RowKey), RangeStamp>,
}

/// One dependency, seen then and now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReadCheck {
    Point {
        seen: Option<Stamp>,
        now: Option<Stamp>,
    },
    Range {
        seen: RangeStamp,
        now: RangeStamp,
    },
}

impl ReadSet {
    /// Every dependency paired with what `current` holds now.
    pub(crate) fn checks<'a>(
        &'a self,
        current: &'a RowSpace,
    ) -> impl Iterator<Item = ReadCheck> + 'a {
        let points = self.points.iter().map(|(key, seen)| ReadCheck::Point {
            seen: *seen,
            now: current.get(key).map(|row| row.stamp()),
        });
        let ranges = self
            .ranges
            .iter()
            .map(|((low, high), seen)| ReadCheck::Range {
                seen: *seen,
                now: current.range_stamp(&(*low..=*high)),
            });
        points.chain(ranges)
    }
}

#[derive(Clone, Default)]
pub(crate) struct Draft {
    candidate: RowCandidate,
    reads: ReadSet,
}

impl Draft {
    pub(crate) fn new(base: RowSpace) -> Self {
        Self {
            candidate: RowCandidate::new(base),
            reads: ReadSet::default(),
        }
    }

    pub(crate) fn get(&mut self, key: &RowKey) -> Option<Cell> {
        self.note_point(key);
        self.candidate.get(key)
    }

    pub(crate) fn contains(&mut self, key: &RowKey) -> bool {
        self.note_point(key);
        self.candidate.contains(key)
    }

    pub(crate) fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: impl FnMut(&RowKey, &Cell),
    ) {
        self.note_range(range);
        self.candidate.scan(range, each);
    }

    pub(crate) fn count(&mut self, range: &RangeInclusive<RowKey>) -> u64 {
        self.note_range(range);
        self.candidate.count(range)
    }

    /// Writes `cell` at `key`. A write depends on the version it replaces,
    /// so two commits writing one row never both land on a stale base.
    pub(crate) fn put(&mut self, key: RowKey, cell: Cell) {
        self.note_point(&key);
        self.candidate.put(key, cell);
    }

    pub(crate) fn delete(&mut self, key: RowKey) {
        self.note_point(&key);
        self.candidate.delete(key);
    }

    /// The fields at `key` without recording a dependency: for maintenance
    /// whose outcome the fence re-derives (index feeding).
    pub(crate) fn peek(&self, key: &RowKey) -> Option<Cell> {
        self.candidate.get(key)
    }

    pub(crate) fn changes(&self) -> Vec<RowChange> {
        self.candidate.changes()
    }

    pub(crate) fn reads(&self) -> &ReadSet {
        &self.reads
    }

    pub(crate) fn base(&self) -> &RowSpace {
        self.candidate.base()
    }

    fn note_point(&mut self, key: &RowKey) {
        let base = &self.candidate;
        self.reads
            .points
            .entry(*key)
            .or_insert_with(|| base.base().get(key).map(|row| row.stamp()));
    }

    fn note_range(&mut self, range: &RangeInclusive<RowKey>) {
        let base = &self.candidate;
        self.reads
            .ranges
            .entry((*range.start(), *range.end()))
            .or_insert_with(|| base.base().range_stamp(range));
    }
}
