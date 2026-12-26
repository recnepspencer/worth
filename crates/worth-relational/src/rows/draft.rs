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
use super::read_set::ReadSet;
use super::space::{RowChange, RowSpace};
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

    /// A private write set over the settled prefix, with the original fences.
    pub(crate) fn over_prefix(&self, prefix: &RowSpace) -> Self {
        Self::from_candidate(Arc::new(RowCandidate::over_prefix(self.base(), prefix)))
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
            return self.candidate.after_read(key, base);
        }
        self.candidate.get(key)
    }

    pub(crate) fn contains(&mut self, key: &RowKey) -> Result<bool, Error> {
        self.note_point(key)?;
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
        self.note_range(range)?;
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
        self.note_range(range)?;
        self.candidate.count(range)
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
        self.note_point(&key)?;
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

    pub fn changes(&self) -> Result<Vec<RowChange>, Error> {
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
        Ok(row.map(|row| row.cell().clone()))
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
    pub fn note_read(&mut self, key: &RowKey) -> Result<(), Error> {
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
