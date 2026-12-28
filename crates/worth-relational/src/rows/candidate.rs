//! A transient batch of writes over one immutable row space. Reads see the
//! writes; dropping the candidate is the whole rollback, in O(1). Each write
//! remembers the commit phase that made it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Bound, RangeInclusive};
use std::sync::{Arc, OnceLock};

use super::cell::StoredCell;
use super::cell::{Phase, AUTHORED};
use super::key::RowKey;
use super::read::RowCursor;
use super::space::{RowChange, RowSpace};
use crate::Error;

/// One pending write: the fields (`None` deletes) and the phase it took.
#[derive(Clone)]
struct Written {
    after: Option<StoredCell>,
    phase: Phase,
    // A producer can replace an attempted action write before admission.
    authored: bool,
}

/// One key's pre-stage candidate state so a failed `Draft::try_write` can
/// unwind only its touched keys instead of cloning the full candidate map.
#[derive(Clone)]
pub(super) struct SavedWrite {
    written: Option<Written>,
    restamped: bool,
}

#[derive(Clone)]
pub(super) struct RowCandidate {
    /// Persistent image under these local writes. On a speculative worker
    /// this already contains every accepted phase of the transaction.
    root: RowSpace,
    /// Original pre-action image for committed reads and writer fences.
    opening: Option<Arc<RowSpace>>,
    writes: BTreeMap<RowKey, Written>,
    // Shared with readers of this revision only. A rebase changes the before images.
    effective: OnceLock<Arc<Vec<RowChange>>>,
    /// Keys written to take this commit's stamp even where the cell is the
    /// base's: a merge's writes ([`Self::restamp`]).
    restamped: BTreeSet<RowKey>,
    /// The phase new writes take.
    phase: Phase,
}

impl RowCandidate {
    pub(crate) fn new(base: RowSpace) -> Self {
        Self {
            effective: OnceLock::new(),
            root: base,
            opening: None,
            writes: BTreeMap::new(),
            restamped: BTreeSet::new(),
            phase: AUTHORED,
        }
    }

    /// Makes every later write take `phase`.
    pub(crate) fn enter_phase(&mut self, phase: Phase) {
        self.phase = phase;
    }

    pub(super) fn phase(&self) -> Phase {
        self.phase
    }

    pub(super) fn snapshot_key(&self, key: &RowKey) -> SavedWrite {
        SavedWrite {
            written: self.writes.get(key).cloned(),
            restamped: self.restamped.contains(key),
        }
    }

    pub(super) fn restore_key(&mut self, key: RowKey, saved: SavedWrite) {
        self.effective.take();
        match saved.written {
            Some(written) => {
                self.writes.insert(key, written);
            }
            None => {
                self.writes.remove(&key);
            }
        }
        if saved.restamped {
            self.restamped.insert(key);
        } else {
            self.restamped.remove(&key);
        }
    }

    /// The same writes over `base`.
    pub(super) fn onto(&self, base: RowSpace) -> Self {
        Self {
            effective: OnceLock::new(),
            root: base,
            opening: None,
            ..self.clone()
        }
    }

    pub(super) fn over_prefix(opening: &RowSpace, prefix: &RowSpace) -> Self {
        Self {
            opening: Some(Arc::new(opening.clone())),
            ..Self::new(prefix.clone())
        }
    }

    pub(crate) fn base(&self) -> &RowSpace {
        self.opening.as_deref().unwrap_or(&self.root)
    }

    /// The first tracked read already loaded the committed cell. Reuse it
    /// only when that was also the root underlying this draft.
    pub(super) fn after_read(
        &self,
        key: &RowKey,
        base: Option<super::Atom>,
    ) -> Result<Option<StoredCell>, Error> {
        if self.opening.is_some() {
            return self.get(key);
        }
        Ok(match self.writes.get(key) {
            Some(write) => write.after.clone(),
            None => base.map(|row| row.cell().clone()),
        })
    }

    pub(crate) fn get(&self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        match self.writes.get(key) {
            Some(write) => Ok(write.after.clone()),
            None => Ok(self.root.get(key)?.map(|row| row.cell().clone())),
        }
    }

    pub(crate) fn contains(&self, key: &RowKey) -> Result<bool, Error> {
        match self.writes.get(key) {
            Some(write) => Ok(write.after.is_some()),
            None => Ok(self.root.get(key)?.is_some()),
        }
    }

    pub(crate) fn put(&mut self, key: RowKey, cell: StoredCell) {
        self.write(key, Some(cell));
    }

    pub(crate) fn delete(&mut self, key: RowKey) {
        self.restamped.remove(&key);
        self.write(key, None);
    }

    fn write(&mut self, key: RowKey, after: Option<StoredCell>) {
        self.effective.take();
        let write = self.writes.entry(key).or_insert(Written {
            after: None,
            phase: self.phase,
            authored: false,
        });
        write.after = after;
        write.phase = self.phase;
        write.authored |= self.phase == AUTHORED;
    }

    /// Writes `cell` at `key` as a change even when it is the base's cell,
    /// so the row takes this commit's stamp: a merge writes every key it
    /// decides at the merge clock unless it may keep the target's atom.
    pub(crate) fn restamp(&mut self, key: RowKey, cell: StoredCell) {
        self.restamped.insert(key);
        self.put(key, cell);
    }

    /// The rows of `range` as the candidate sees them, in key order.
    pub(crate) fn scan(
        &self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &StoredCell),
    ) -> Result<(), Error> {
        self.scan_while(range, |key, cell| {
            each(key, cell);
            Ok(true)
        })
    }

    /// Merge in key order until the reader has enough visible rows.
    pub(crate) fn scan_while(
        &self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &StoredCell) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let mut written = self.overlay(range).peekable();
        let mut more = true;
        self.root.scan_while(range, |key, row| {
            while let Some((pending, cell)) = written.next_if(|(pending, _)| *pending < key) {
                if let Some(cell) = cell
                    && !each(pending, cell)?
                {
                    more = false;
                    return Ok(false);
                }
            }
            more = match written.next_if(|(pending, _)| *pending == key) {
                Some((_, Some(cell))) => each(key, cell)?,
                Some((_, None)) => true,
                None => each(key, row.cell())?,
            };
            Ok(more)
        })?;
        if more {
            for (pending, cell) in written {
                if let Some(cell) = cell
                    && !each(pending, cell)?
                {
                    break;
                }
            }
        }
        Ok(())
    }

    /// How many rows `range` holds: the base's O(log N) count corrected by
    /// the pending writes inside the range.
    pub(super) fn count(
        &self,
        range: &RangeInclusive<RowKey>,
        opening_count: u64,
    ) -> Result<u64, Error> {
        // Only a speculative worker sees a settled prefix different from
        // the opening root whose stamp the draft has already recorded.
        let mut count = if self.opening.is_some() {
            self.root.range_stamp(range)?.count
        } else {
            opening_count
        };
        for (key, cell) in self.overlay(range) {
            match (self.root.get(key)?.is_some(), cell.is_some()) {
                (false, true) => count += 1,
                (true, false) => count -= 1,
                _ => {}
            }
        }
        Ok(count)
    }

    /// Every key written, whether or not the write changed it.
    pub(crate) fn written(&self) -> Vec<RowKey> {
        self.writes.keys().copied().collect()
    }

    /// Include attempted writes even if settlement replaced them.
    pub(crate) fn attempts(&self) -> impl Iterator<Item = (RowKey, bool)> + '_ {
        self.writes
            .iter()
            .map(|(key, write)| (*key, write.authored))
    }

    /// The effective changes against the base. An authored write that
    /// leaves a row's canonical value as it was is no change at all, so it
    /// never bumps the row's stamp, unless it is a restamp. A later phase writes only what differs
    /// from the phase before it, so its writes all stand, even one that
    /// returns a row to its base value.
    pub(crate) fn changes(&self) -> Result<Arc<Vec<RowChange>>, Error> {
        if let Some(changes) = self.effective.get() {
            return Ok(changes.clone());
        }
        let mut changes = Vec::with_capacity(self.writes.len());
        let mut cursor = RowCursor::new(&self.root);
        for (key, Written { after, phase, .. }) in &self.writes {
            let before = cursor.atom(key)?;
            let same = match (&before, after) {
                (Some(row), Some(cell)) => row.cell() == cell,
                (None, None) => true,
                _ => false,
            };
            if !same || *phase != AUTHORED || self.restamped.contains(key) {
                changes.push(RowChange {
                    key: *key,
                    before,
                    after: after.clone(),
                    phase: *phase,
                });
            }
        }
        Ok(self.effective.get_or_init(|| Arc::new(changes)).clone())
    }

    pub(super) fn overlaps(&self, range: &RangeInclusive<RowKey>) -> bool {
        // A committed-leaf shortcut cannot see the settled prefix.
        self.opening.is_some()
            || self
                .writes
                .last_key_value()
                .is_some_and(|(last, _)| last >= range.start())
                && self
                    .writes
                    .first_key_value()
                    .is_some_and(|(first, _)| first <= range.end())
                && self.overlay(range).next().is_some()
    }

    fn overlay<'a>(
        &'a self,
        range: &RangeInclusive<RowKey>,
    ) -> impl Iterator<Item = (&'a RowKey, &'a Option<StoredCell>)> + 'a {
        self.writes
            .range((
                Bound::Included(*range.start()),
                Bound::Included(*range.end()),
            ))
            .map(|(key, write)| (key, &write.after))
    }
}
