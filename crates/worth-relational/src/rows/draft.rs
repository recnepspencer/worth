//! A candidate that remembers what it read. Every point read records the
//! version its base held, and every range read records the range's count
//! and newest stamp, so the writer fence can prove later, without re-running
//! the action, that nothing it depended on changed.

use std::collections::{btree_map::Entry, BTreeMap};
use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_id::Stamp;

use super::candidate::RowCandidate;
use super::cell::{Cell, Phase};
use super::key::RowKey;
use super::space::{RangeStamp, RowChange, RowSpace};
use crate::Error;

/// What a draft depended on.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReadSet {
    /// Disclosure can change with time even if no row stamp moves.
    pub(crate) disclosure: bool,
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
    pub(crate) fn is_empty(&self) -> bool {
        self.points.is_empty() && self.ranges.is_empty()
    }

    pub(crate) fn observes(&self, key: &RowKey) -> bool {
        self.points.contains_key(key) || self.ranges.keys().any(|(a, b)| a <= key && key <= b)
    }

    /// Every dependency paired with what `current` holds now.
    pub(crate) fn checks<'a>(
        &'a self,
        current: &'a RowSpace,
    ) -> impl Iterator<Item = Result<ReadCheck, Error>> + 'a {
        let points = self.points.iter().map(|(key, seen)| {
            Ok(ReadCheck::Point {
                seen: *seen,
                now: current.get(key)?.map(|row| row.stamp()),
            })
        });
        let ranges = self.ranges.iter().map(|((low, high), seen)| {
            Ok(ReadCheck::Range {
                seen: *seen,
                now: current.range_stamp(&(*low..=*high))?,
            })
        });
        points.chain(ranges)
    }
}

#[derive(Clone)]
pub(crate) struct Draft {
    candidate: Arc<RowCandidate>,
    reads: ReadSet,
}

impl Draft {
    pub(crate) fn new(base: RowSpace) -> Self {
        Self {
            candidate: Arc::new(RowCandidate::new(base)),
            reads: ReadSet::default(),
        }
    }

    /// Share the immutable root and pending edits, with independent evidence.
    pub(crate) fn fork(&self) -> Self {
        Self {
            candidate: self.candidate.clone(),
            reads: ReadSet::default(),
        }
    }

    pub(crate) fn adopt(&mut self, observed: ReadSet) {
        self.reads.disclosure |= observed.disclosure;
        self.reads.points.extend(observed.points);
        self.reads.ranges.extend(observed.ranges);
    }

    pub(crate) fn into_reads(self) -> ReadSet {
        self.reads
    }

    pub(crate) fn restore(&mut self, saved: Self) {
        self.candidate = saved.candidate;
    }

    /// Roll back only pending writes on refusal. The caller can act on
    /// the refusal, so every read that decided it still fences publication.
    pub(crate) fn try_write(
        &mut self,
        write: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let saved = self.fork();
        if let Err(error) = write(self) {
            self.restore(saved);
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn get(&mut self, key: &RowKey) -> Result<Option<Cell>, Error> {
        // Record the base stamp and serve an unedited cell in one descent.
        if let Entry::Vacant(entry) = self.reads.points.entry(*key) {
            let base = self.candidate.base().get(key)?;
            entry.insert(base.as_ref().map(super::Atom::stamp));
            return Ok(self
                .candidate
                .pending(key)
                .unwrap_or_else(|| base.map(|row| row.cell().clone())));
        }
        self.candidate.get(key)
    }

    pub(crate) fn contains(&mut self, key: &RowKey) -> Result<bool, Error> {
        self.note_point(key)?;
        self.candidate.contains(key)
    }

    pub(crate) fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: impl FnMut(&RowKey, &Cell),
    ) -> Result<(), Error> {
        self.note_range(range)?;
        self.candidate.scan(range, each)
    }

    pub(crate) fn count(&mut self, range: &RangeInclusive<RowKey>) -> Result<u64, Error> {
        self.note_range(range)?;
        self.candidate.count(range)
    }

    /// Writes `cell` at `key`. A write depends on the version it replaces,
    /// so two commits writing one row never both land on a stale base.
    pub(crate) fn put(&mut self, key: RowKey, cell: Cell) -> Result<(), Error> {
        self.note_point(&key)?;
        Arc::make_mut(&mut self.candidate).put(key, cell);
        Ok(())
    }

    pub(crate) fn delete(&mut self, key: RowKey) -> Result<(), Error> {
        self.note_point(&key)?;
        Arc::make_mut(&mut self.candidate).delete(key);
        Ok(())
    }

    /// Writes `cell` at `key` stamped by this commit even when the cell is
    /// unchanged ([`RowCandidate::restamp`]).
    pub(crate) fn restamp(&mut self, key: RowKey, cell: Cell) -> Result<(), Error> {
        self.note_point(&key)?;
        Arc::make_mut(&mut self.candidate).restamp(key, cell);
        Ok(())
    }

    /// The fields at `key` without recording a dependency: for maintenance
    /// whose outcome the fence re-derives (index feeding).
    pub(crate) fn peek(&self, key: &RowKey) -> Result<Option<Cell>, Error> {
        self.candidate.get(key)
    }

    pub(crate) fn changes(&self) -> Result<Vec<RowChange>, Error> {
        self.candidate.changes()
    }

    /// Every key written, a write of a row's own value included.
    pub(crate) fn written(&self) -> Vec<RowKey> {
        self.candidate.written()
    }

    /// Makes every later write take `phase` of the commit.
    pub(crate) fn enter_phase(&mut self, phase: Phase) {
        Arc::make_mut(&mut self.candidate).enter_phase(phase);
    }

    pub(crate) fn note_disclosure(&mut self) {
        self.reads.disclosure = true;
    }

    pub(crate) fn reads(&self) -> &ReadSet {
        &self.reads
    }

    pub(crate) fn base(&self) -> &RowSpace {
        self.candidate.base()
    }

    /// The fields at `key` as committed when the draft began, ignoring its
    /// own writes; still a recorded read.
    pub(crate) fn get_committed(&mut self, key: &RowKey) -> Result<Option<Cell>, Error> {
        self.note_point(key)?;
        Ok(self
            .candidate
            .base()
            .get(key)?
            .map(|row| row.cell().clone()))
    }

    /// [`Draft::scan`] of the rows as committed when the draft began.
    pub(crate) fn scan_committed(
        &mut self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &Cell),
    ) -> Result<(), Error> {
        self.note_range(range)?;
        self.candidate
            .base()
            .scan(range, |key, row| each(key, row.cell()))
    }

    /// Records a read of `key` made on the draft's behalf through another
    /// reader of the same rows, so the fence re-checks it.
    pub(crate) fn note_read(&mut self, key: &RowKey) -> Result<(), Error> {
        self.note_point(key)
    }

    /// Records a range read made on the draft's behalf, so the fence
    /// re-checks the range's count and newest stamp, empty or not.
    pub(crate) fn note_range_read(&mut self, range: &RangeInclusive<RowKey>) -> Result<(), Error> {
        self.note_range(range)
    }

    fn note_point(&mut self, key: &RowKey) -> Result<(), Error> {
        if let Entry::Vacant(entry) = self.reads.points.entry(*key) {
            let seen = self.candidate.base().get(key)?.map(|row| row.stamp());
            entry.insert(seen);
        }
        Ok(())
    }

    fn note_range(&mut self, range: &RangeInclusive<RowKey>) -> Result<(), Error> {
        let bounds = (*range.start(), *range.end());
        if let Entry::Vacant(entry) = self.reads.ranges.entry(bounds) {
            let seen = self.candidate.base().range_stamp(range)?;
            entry.insert(seen);
        }
        Ok(())
    }
}
