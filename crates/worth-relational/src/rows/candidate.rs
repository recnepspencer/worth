//! A transient batch of writes over one immutable row space. Reads see the
//! writes; dropping the candidate is the whole rollback, in O(1).

use std::collections::BTreeMap;
use std::ops::{Bound, RangeInclusive};

use super::cell::Cell;
use super::key::RowKey;
use super::space::{RowChange, RowSpace};

#[derive(Clone, Default)]
pub(crate) struct RowCandidate {
    base: RowSpace,
    writes: BTreeMap<RowKey, Option<Cell>>,
}

impl RowCandidate {
    pub(crate) fn new(base: RowSpace) -> Self {
        Self {
            base,
            writes: BTreeMap::new(),
        }
    }

    pub(crate) fn base(&self) -> &RowSpace {
        &self.base
    }

    pub(crate) fn get(&self, key: &RowKey) -> Option<Cell> {
        match self.writes.get(key) {
            Some(written) => written.clone(),
            None => self.base.get(key).map(|row| row.cell().clone()),
        }
    }

    pub(crate) fn contains(&self, key: &RowKey) -> bool {
        match self.writes.get(key) {
            Some(written) => written.is_some(),
            None => self.base.get(key).is_some(),
        }
    }

    pub(crate) fn put(&mut self, key: RowKey, cell: Cell) {
        self.writes.insert(key, Some(cell));
    }

    pub(crate) fn delete(&mut self, key: RowKey) {
        self.writes.insert(key, None);
    }

    /// The rows of `range` as the candidate sees them, in key order.
    pub(crate) fn scan(
        &self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &Cell),
    ) {
        let mut written = self.overlay(range).peekable();
        self.base.scan(range, |key, row| {
            while let Some((pending, cell)) = written.next_if(|(pending, _)| *pending < key) {
                if let Some(cell) = cell {
                    each(pending, cell);
                }
            }
            match written.next_if(|(pending, _)| *pending == key) {
                Some((_, Some(cell))) => each(key, cell),
                Some((_, None)) => {}
                None => each(key, row.cell()),
            }
        });
        for (pending, cell) in written {
            if let Some(cell) = cell {
                each(pending, cell);
            }
        }
    }

    /// How many rows `range` holds: the base's O(log N) count corrected by
    /// the pending writes inside the range.
    pub(crate) fn count(&self, range: &RangeInclusive<RowKey>) -> u64 {
        let mut count = self.base.range_stamp(range).count;
        for (key, cell) in self.overlay(range) {
            match (self.base.get(key).is_some(), cell.is_some()) {
                (false, true) => count += 1,
                (true, false) => count -= 1,
                _ => {}
            }
        }
        count
    }

    /// The effective changes against the base, skipping writes that leave a
    /// row as it was.
    pub(crate) fn changes(&self) -> Vec<RowChange> {
        self.writes
            .iter()
            .filter_map(|(key, after)| {
                let before = self.base.get(key).cloned();
                let same = match (&before, after) {
                    (Some(row), Some(cell)) => row.cell() == cell,
                    (None, None) => true,
                    _ => false,
                };
                (!same).then(|| RowChange {
                    key: *key,
                    before,
                    after: after.clone(),
                })
            })
            .collect()
    }

    fn overlay<'a>(
        &'a self,
        range: &RangeInclusive<RowKey>,
    ) -> impl Iterator<Item = (&'a RowKey, &'a Option<Cell>)> + 'a {
        self.writes.range((
            Bound::Included(*range.start()),
            Bound::Included(*range.end()),
        ))
    }
}
