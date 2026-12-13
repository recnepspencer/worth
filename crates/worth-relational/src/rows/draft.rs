//! A candidate that remembers what it read. Every point read records the
//! version its base held, and every range read records the range's count
//! and newest stamp, so the writer fence can prove later, without re-running
//! the action, that nothing it depended on changed.

use std::cmp::Reverse;
use std::collections::{btree_map::Entry, BTreeMap};
use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_id::Stamp;

use super::candidate::RowCandidate;
use super::cell::{Cell, Phase, RowVersion};
use super::key::RowKey;
use super::read::RowCursor;
use super::space::{RangeStamp, RowChange, RowSpace};
use crate::Error;

/// What a draft depended on.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReadSet {
    /// Positive decisions for the reply. Speculative forks start empty and
    /// contribute their evidence only when their reads are adopted.
    pub(crate) release: std::sync::OnceLock<Arc<worth_authz::DisclosureReads>>,
    /// Disclosure can change with time even if no row stamp moves.
    pub(crate) disclosure: bool,
    // Fanout fences arrive in increasing entity order. Put those inserts
    // at the start of each B-tree node's linear search, then iterate in
    // canonical order when checking the fence.
    points: BTreeMap<Reverse<RowKey>, Option<Stamp>>,
    ranges: BTreeMap<Reverse<(RowKey, RowKey)>, RangeStamp>,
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
        self.points.contains_key(&Reverse(*key))
            || self
                .ranges
                .keys()
                .any(|Reverse((a, b))| a <= key && key <= b)
    }

    /// Every dependency paired with what `current` holds now.
    pub(crate) fn checks<'a>(
        &'a self,
        current: &'a RowSpace,
    ) -> impl Iterator<Item = Result<ReadCheck, Error>> + 'a {
        let points = self.points.iter().rev().map(|(Reverse(key), seen)| {
            Ok(ReadCheck::Point {
                seen: *seen,
                now: current.get(key)?.map(|row| row.stamp()),
            })
        });
        let ranges = self
            .ranges
            .iter()
            .rev()
            .map(|(Reverse((low, high)), seen)| {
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
    originals: Option<BTreeMap<RowKey, Option<Cell>>>,
}

impl Draft {
    pub(crate) fn new(base: RowSpace) -> Self {
        Self {
            candidate: Arc::new(RowCandidate::new(base)),
            reads: ReadSet::default(),
            originals: None,
        }
    }

    /// Share the immutable root and pending edits, with independent evidence.
    pub(crate) fn fork(&self) -> Self {
        Self {
            candidate: self.candidate.clone(),
            reads: ReadSet::default(),
            originals: None,
        }
    }

    pub(crate) fn adopt(&mut self, observed: ReadSet) {
        if let Some(reads) = observed.release.into_inner() {
            self.reads.release.get_or_init(Arc::default).include(&reads);
        }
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
        if let Entry::Vacant(entry) = self.reads.points.entry(Reverse(*key)) {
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
        mut each: impl FnMut(&RowKey, &Cell),
    ) -> Result<(), Error> {
        if !range.is_empty()
            && !self.candidate.overlaps(range)
            && self.scan_resident(range, &mut each)
        {
            return Ok(());
        }
        self.note_range(range)?;
        self.candidate.scan(range, each)
    }

    /// Record the entire range before scanning. The callback can use
    /// the same draft to decide visibility, including on the last item.
    pub(crate) fn scan_while(
        &mut self,
        range: &RangeInclusive<RowKey>,
        committed: bool,
        mut each: impl FnMut(&RowKey, &Cell) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        self.note_range(range)?;
        if committed {
            self.candidate
                .base()
                .scan_while(range, |key, row| each(key, row.cell()))
        } else {
            self.candidate.scan_while(range, each)
        }
    }

    /// A short, unedited adjacency on one resident leaf can supply both
    /// the fence summary and its rows in one descent. Cold or split ranges
    /// keep the ordinary fallible summary-before-scan path.
    fn scan_resident(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(&RowKey, &Cell),
    ) -> bool {
        let mut cursor = RowCursor::new(self.candidate.base());
        let Some((seen, rows)) = cursor.adjacency(range) else {
            return false;
        };
        self.reads
            .ranges
            .entry(Reverse((*range.start(), *range.end())))
            .or_insert(seen);
        for (key, row) in rows {
            if let RowVersion::Cell { cell, .. } = row {
                each(key, cell);
            }
        }
        true
    }

    pub(crate) fn count(&mut self, range: &RangeInclusive<RowKey>) -> Result<u64, Error> {
        self.note_range(range)?;
        self.candidate.count(range)
    }

    /// Capture each pre-stage cell once, including indirect edge cleanup.
    pub(crate) fn begin_stage(&mut self) {
        self.originals = Some(BTreeMap::new());
    }

    pub(crate) fn end_stage(&mut self) -> BTreeMap<RowKey, Option<Cell>> {
        self.originals.take().unwrap_or_default()
    }

    fn note_write(&mut self, key: RowKey) -> Result<(), Error> {
        self.note_point(&key)?;
        if let Some(originals) = &mut self.originals
            && let Entry::Vacant(at) = originals.entry(key)
        {
            at.insert(self.candidate.get(&key)?);
        }
        Ok(())
    }

    /// Writes `cell` at `key`. A write depends on the version it replaces,
    /// so two commits writing one row never both land on a stale base.
    pub(crate) fn put(&mut self, key: RowKey, cell: Cell) -> Result<(), Error> {
        self.note_write(key)?;
        Arc::make_mut(&mut self.candidate).put(key, cell);
        Ok(())
    }

    pub(crate) fn delete(&mut self, key: RowKey) -> Result<(), Error> {
        self.note_write(key)?;
        Arc::make_mut(&mut self.candidate).delete(key);
        Ok(())
    }

    /// Writes `cell` at `key` stamped by this commit even when the cell is
    /// unchanged ([`RowCandidate::restamp`]).
    pub(crate) fn restamp(&mut self, key: RowKey, cell: Cell) -> Result<(), Error> {
        self.note_write(key)?;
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

    pub(crate) fn attempts(&self) -> impl Iterator<Item = (RowKey, bool)> + '_ {
        self.candidate.attempts()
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
        let row = self.base().get(key)?;
        self.reads
            .points
            .entry(Reverse(*key))
            .or_insert_with(|| row.as_ref().map(super::Atom::stamp));
        Ok(row.map(|row| row.cell().clone()))
    }

    /// [`Draft::scan`] of the rows as committed when the draft began.
    pub(crate) fn scan_committed(
        &mut self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &Cell),
    ) -> Result<(), Error> {
        if self.scan_resident(range, &mut each) {
            return Ok(());
        }
        self.note_range(range)?;
        self.candidate
            .base()
            .scan(range, |key, row| each(key, row.cell()))
    }

    /// Fence the base in dependency order. Keep separate leaf positions
    /// for entity bundles, directory rows and the edges between them.
    pub(crate) fn settlement_reads(&mut self) -> SettlementReads<'_> {
        let base = self.candidate.base();
        SettlementReads {
            reads: &mut self.reads,
            base,
            fields: RowCursor::new(base),
            system: RowCursor::new(base),
            edges: RowCursor::new(base),
        }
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
        if let Entry::Vacant(entry) = self.reads.points.entry(Reverse(*key)) {
            let seen = self.candidate.base().get(key)?.map(|row| row.stamp());
            entry.insert(seen);
        }
        Ok(())
    }

    fn note_range(&mut self, range: &RangeInclusive<RowKey>) -> Result<(), Error> {
        let bounds = (*range.start(), *range.end());
        if let Entry::Vacant(entry) = self.reads.ranges.entry(Reverse(bounds)) {
            let seen = self.candidate.base().range_stamp(range)?;
            entry.insert(seen);
        }
        Ok(())
    }
}

/// The graph evaluates against authored rows. Its observations name
/// keys, while the writer's proof must always use pre-action versions.
pub(crate) struct SettlementReads<'a> {
    reads: &'a mut ReadSet,
    base: &'a RowSpace,
    fields: RowCursor<'a>,
    system: RowCursor<'a>,
    edges: RowCursor<'a>,
}

impl SettlementReads<'_> {
    pub(crate) fn point(&mut self, key: RowKey) -> Result<(), Error> {
        if let Entry::Vacant(entry) = self.reads.points.entry(Reverse(key)) {
            let cursor = if key.bundled() {
                &mut self.fields
            } else {
                &mut self.system
            };
            entry.insert(cursor.atom(&key)?.map(|row| row.stamp()));
        }
        Ok(())
    }

    pub(crate) fn range(&mut self, low: RowKey, high: RowKey) -> Result<(), Error> {
        if let Entry::Vacant(entry) = self.reads.ranges.entry(Reverse((low, high))) {
            let range = low..=high;
            let seen = match self.edges.adjacency(&range) {
                Some((stamp, _)) => stamp,
                None => self.base.range_stamp(&range)?,
            };
            entry.insert(seen);
        }
        Ok(())
    }
}
