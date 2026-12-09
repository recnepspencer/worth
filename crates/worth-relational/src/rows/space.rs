//! One persistent row space: a copy-on-write tree of rows whose summaries
//! answer a range's length and newest stamp in O(log N).

use std::ops::RangeInclusive;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};

use super::cell::{Cell, RowVersion};
use super::key::RowKey;

type Tree = PTree<RowKey, RowVersion, CountAndMaxStamp>;

/// What a range held when it was read: enough to prove it unchanged later,
/// because every new write carries a stamp newer than any already present.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RangeStamp {
    pub(crate) count: u64,
    pub(crate) newest: Option<Stamp>,
}

impl From<CountAndMaxStamp> for RangeStamp {
    fn from(summary: CountAndMaxStamp) -> Self {
        Self {
            count: summary.count(),
            newest: summary.max_stamp(),
        }
    }
}

/// One row change: the version it replaced and the fields it wrote.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RowChange {
    pub(crate) key: RowKey,
    pub(crate) before: Option<RowVersion>,
    pub(crate) after: Option<Cell>,
}

#[derive(Clone)]
pub(crate) struct RowSpace(Tree);

impl Default for RowSpace {
    fn default() -> Self {
        Self(PTree::new(HeapNodeStore::new()))
    }
}

impl RowSpace {
    pub(crate) fn get(&self, key: &RowKey) -> Option<&RowVersion> {
        self.0.get(key)
    }

    pub(crate) fn range_stamp(&self, range: &RangeInclusive<RowKey>) -> RangeStamp {
        self.0.range_summary(range.start()..=range.end()).into()
    }

    /// Calls `each` for every row in `range`, in key order.
    pub(crate) fn scan(
        &self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &RowVersion),
    ) {
        self.0
            .visit(range.clone(), |_| true, |key, row| each(key, row));
    }

    /// Writes `changes` in one descent, stamping every written row `stamp`.
    pub(crate) fn apply(&mut self, changes: &[RowChange], stamp: Stamp) {
        self.0
            .edit_batch(changes.iter().map(|change| match &change.after {
                Some(cell) => Edit::Put(change.key, RowVersion::new(stamp, cell.clone())),
                None => Edit::Remove(change.key),
            }));
    }

    /// Writes rows with the versions they already carry, in key order.
    pub(crate) fn restore(&mut self, rows: impl IntoIterator<Item = (RowKey, RowVersion)>) {
        self.0
            .edit_batch(rows.into_iter().map(|(key, row)| Edit::Put(key, row)));
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&RowKey, &RowVersion)> {
        self.0.iter()
    }
}
