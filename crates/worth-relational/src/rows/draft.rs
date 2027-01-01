//! A candidate that records base versions of point reads and count/newest
//! stamps of range reads so the writer fence can prove inputs unchanged.

use std::cmp::Reverse;
use std::collections::{btree_map::Entry, BTreeMap};
use std::ops::RangeInclusive;
use std::sync::Arc;

use super::candidate::{RowCandidate, SavedWrite};
use super::cell::{Phase, RowVersion, StoredCell};
use super::key::RowKey;
use super::read::RowCursor;
use super::read_set::{ReadSet, SettlementReads};
use super::space::{RangeStamp, RowChange, RowSpace};
use crate::Error;

/// Records each key's first pre-stage state: candidate snapshot for O(touched)
/// rollback and, when requested by `begin_stage`, its prior cell image.
#[derive(Clone)]
pub(super) struct StageLog {
    cells: bool,
    pub(super) entries: BTreeMap<RowKey, (Option<Option<StoredCell>>, SavedWrite)>,
}

#[derive(Clone)]
pub struct Draft {
    candidate: Arc<RowCandidate>,
    reads: ReadSet,
    pub(super) originals: Option<StageLog>,
}

impl Draft {
    pub fn new(base: RowSpace) -> Self {
        Self::from_candidate(Arc::new(RowCandidate::new(base)))
    }

    fn from_candidate(candidate: Arc<RowCandidate>) -> Self {
        Self {
            candidate,
            reads: ReadSet::default(),
            originals: None,
        }
    }

    /// Share the immutable root and pending edits, with independent evidence.
    pub(crate) fn fork(&self) -> Self {
        Self::from_candidate(self.candidate.clone())
    }

    /// The same writes and evidence over `base`, on which every read holds.
    pub(crate) fn onto(&self, base: RowSpace) -> Self {
        Self {
            candidate: Arc::new(self.candidate.onto(base)),
            reads: self.reads.clone(),
            originals: None,
        }
    }

    pub(crate) fn adopt(&mut self, observed: ReadSet) {
        if let Some(reads) = observed.release.into_inner() {
            self.reads.release.get_or_init(Arc::default).include(&reads);
        }
        if let Some(end) = observed.valid_until {
            self.bound_validity(end);
        }
        self.reads.table_scans += observed.table_scans;
        self.reads.scanned_rows += observed.scanned_rows;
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

    /// Roll back only pending writes on refusal, unwinding touched keys via
    /// stage records in O(touched log W) instead of cloning the full candidate.
    /// The caller can act on the refusal, so every read that decided it still
    /// fences publication.
    pub(crate) fn try_write(
        &mut self,
        write: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let outer = self.originals.take();
        let phase = self.candidate.phase();
        self.originals = Some(StageLog {
            cells: outer.is_some(),
            entries: BTreeMap::new(),
        });
        let result = write(self);
        let inner = self.originals.take();
        match result {
            Ok(()) => {
                if let Some(mut outer) = outer {
                    if let Some(inner) = inner {
                        for (key, record) in inner.entries {
                            outer.entries.entry(key).or_insert(record);
                        }
                    }
                    self.originals = Some(outer);
                }
                Ok(())
            }
            Err(error) => {
                if let Some(inner) = inner
                    && (!inner.entries.is_empty() || self.candidate.phase() != phase)
                {
                    let candidate = Arc::make_mut(&mut self.candidate);
                    for (key, (_, saved)) in inner.entries {
                        candidate.restore_key(key, saved);
                    }
                    candidate.enter_phase(phase);
                }
                self.originals = outer;
                Err(error)
            }
        }
    }

    pub fn get(&mut self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        // Record the base stamp and serve an unedited cell in one descent.
        if let Entry::Vacant(entry) = self.reads.points.entry(Reverse(*key)) {
            let base = self.candidate.base().get(key)?;
            entry.insert(base.as_ref().map(super::Atom::stamp));
            return Ok(self.candidate.after_read(key, base));
        }
        self.candidate.get(key)
    }

    pub(crate) fn contains(&mut self, key: &RowKey) -> Result<bool, Error> {
        self.note_read(key)?;
        self.candidate.contains(key)
    }

    pub fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &StoredCell),
    ) -> Result<(), Error> {
        if !range.is_empty()
            && !self.candidate.overlaps(range)
            && self.scan_resident(range, &mut each)
        {
            return Ok(());
        }
        self.note_range_read(range)?;
        self.candidate.scan(range, each)
    }

    /// Record the entire range before scanning. The callback can use
    /// the same draft to decide visibility, including on the last item.
    pub(crate) fn scan_while(
        &mut self,
        range: &RangeInclusive<RowKey>,
        committed: bool,
        mut each: impl FnMut(&RowKey, &StoredCell) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        self.note_range_read(range)?;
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
        each: &mut dyn FnMut(&RowKey, &StoredCell),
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
        let seen = self.note_range_read(range)?;
        self.candidate.count(range, seen.count)
    }

    /// Capture each pre-stage cell once, including indirect edge cleanup.
    pub fn begin_stage(&mut self) {
        self.originals = Some(StageLog {
            cells: true,
            entries: BTreeMap::new(),
        });
    }

    pub fn end_stage(&mut self) -> BTreeMap<RowKey, Option<StoredCell>> {
        let Some(stage) = self.originals.take() else {
            return BTreeMap::new();
        };
        stage
            .entries
            .into_iter()
            .map(|(key, (cell, _))| (key, cell.flatten()))
            .collect()
    }

    fn note_write(&mut self, key: RowKey) -> Result<(), Error> {
        self.note_read(&key)?;
        if let Some(stage) = &mut self.originals
            && let Entry::Vacant(at) = stage.entries.entry(key)
        {
            let cell = stage.cells.then(|| self.candidate.get(&key)).transpose()?;
            at.insert((cell, self.candidate.snapshot_key(&key)));
        }
        Ok(())
    }

    /// Writes `cell` at `key`. A write depends on the version it replaces,
    /// so two commits writing one row never both land on a stale base.
    pub fn put(&mut self, key: RowKey, cell: StoredCell) -> Result<(), Error> {
        self.note_write(key)?;
        Arc::make_mut(&mut self.candidate).put(key, cell);
        Ok(())
    }

    pub fn delete(&mut self, key: RowKey) -> Result<(), Error> {
        self.note_write(key)?;
        Arc::make_mut(&mut self.candidate).delete(key);
        Ok(())
    }

    /// Writes `cell` at `key` stamped by this commit even when the cell is
    /// unchanged ([`RowCandidate::restamp`]).
    pub fn restamp(&mut self, key: RowKey, cell: StoredCell) -> Result<(), Error> {
        self.note_write(key)?;
        Arc::make_mut(&mut self.candidate).restamp(key, cell);
        Ok(())
    }

    /// The fields at `key` without recording a dependency: for maintenance
    /// whose outcome the fence re-derives (index feeding).
    pub fn peek(&self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        self.candidate.get(key)
    }

    /// Effective changes in key order, shared until a write or rebase
    /// starts a new revision. Earlier images remain immutable.
    pub fn changes(&self) -> Result<Arc<Vec<RowChange>>, Error> {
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

    pub(crate) fn bound_validity(&mut self, end: worth_value::Timestamp) {
        self.reads.valid_until = Some(self.reads.valid_until.map_or(end, |prior| prior.min(end)));
    }

    pub(crate) fn note_disclosure(&mut self) {
        self.reads.disclosure = true;
    }

    pub(crate) fn note_table_scan(&mut self, rows: usize) {
        self.reads.table_scans += 1;
        self.reads.scanned_rows += worth_id::usize_to_u64(rows);
    }

    pub(crate) fn reads(&self) -> &ReadSet {
        &self.reads
    }

    pub fn base(&self) -> &RowSpace {
        self.candidate.base()
    }

    /// The fields at `key` as committed when the draft began, ignoring its
    /// own writes; still a recorded read.
    pub fn get_committed(&mut self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        let row = self.base().get(key)?;
        self.reads
            .points
            .entry(Reverse(*key))
            .or_insert_with(|| row.as_ref().map(super::Atom::stamp));
        Ok(row.map(super::Atom::into_cell))
    }

    /// [`Draft::scan`] of the rows as committed when the draft began.
    pub(crate) fn scan_committed(
        &mut self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &StoredCell),
    ) -> Result<(), Error> {
        if self.scan_resident(range, &mut each) {
            return Ok(());
        }
        self.note_range_read(range)?;
        self.candidate
            .base()
            .scan(range, |key, row| each(key, row.cell()))
    }

    /// Fence the base in dependency order. Keep separate leaf positions
    /// for entity bundles, directory rows and the edges between them.
    pub(crate) fn settlement_reads(&mut self) -> SettlementReads<'_> {
        SettlementReads::new(&mut self.reads, self.candidate.base())
    }

    /// Records a read of `key` made on the draft's behalf through another
    /// reader of the same rows, so the fence re-checks it.
    /// Records a point read so the fence re-checks the row's version.
    pub fn note_read(&mut self, key: &RowKey) -> Result<(), Error> {
        if let Entry::Vacant(entry) = self.reads.points.entry(Reverse(*key)) {
            let seen = self.candidate.base().get(key)?.map(|row| row.stamp());
            entry.insert(seen);
        }
        Ok(())
    }

    /// Records a range read so the fence re-checks count and newest stamp.
    pub(crate) fn note_range_read(
        &mut self,
        range: &RangeInclusive<RowKey>,
    ) -> Result<RangeStamp, Error> {
        let bounds = (*range.start(), *range.end());
        match self.reads.ranges.entry(Reverse(bounds)) {
            Entry::Occupied(entry) => Ok(*entry.get()),
            Entry::Vacant(entry) => Ok(*entry.insert(self.candidate.base().range_stamp(range)?)),
        }
    }
}
