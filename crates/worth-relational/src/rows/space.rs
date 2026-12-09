//! One persistent row space: a copy-on-write tree of rows whose summaries
//! answer a range's length and newest stamp in O(log N).

use std::ops::RangeInclusive;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Edit, PTree};

use super::cell::{phase_stamp, Cell, Phase, RowVersion};
use super::key::RowKey;
use crate::pages::{PagedTreeStore, Pages};
use crate::Error;

pub(crate) type RowTree = PTree<
    RowKey,
    RowVersion,
    CountAndMaxStamp,
    PagedTreeStore<RowKey, RowVersion, CountAndMaxStamp>,
>;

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

/// One row change: the version it replaced, the fields it wrote and the
/// phase of its commit that wrote it (home rows are always phase 0).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RowChange {
    pub(crate) key: RowKey,
    pub(crate) before: Option<RowVersion>,
    pub(crate) after: Option<Cell>,
    pub(crate) phase: Phase,
}

#[derive(Clone)]
pub(crate) struct RowSpace(RowTree);

impl RowSpace {
    pub(crate) fn new(pages: &Pages) -> Self {
        Self(PTree::new(PagedTreeStore::over(pages)))
    }

    pub(crate) fn from_tree(tree: RowTree) -> Self {
        Self(tree)
    }

    pub(crate) fn tree(&self) -> &RowTree {
        &self.0
    }

    pub(crate) fn get(&self, key: &RowKey) -> Result<Option<RowVersion>, Error> {
        Ok(self.0.get(key)?.map(|row| row.clone()))
    }

    pub(crate) fn range_stamp(&self, range: &RangeInclusive<RowKey>) -> Result<RangeStamp, Error> {
        Ok(self.0.range_summary(range.start()..=range.end())?.into())
    }

    /// Calls `each` for every row in `range`, in key order.
    pub(crate) fn scan(
        &self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &RowVersion),
    ) -> Result<(), Error> {
        self.0
            .visit(range.clone(), |_| true, |key, row| each(key, row))?;
        Ok(())
    }

    /// Writes `changes` in one descent, stamping every written row `stamp`.
    pub(crate) fn apply(&mut self, changes: &[RowChange], stamp: Stamp) -> Result<(), Error> {
        self.0 = self
            .0
            .edit_batch(changes.iter().map(|change| match &change.after {
                Some(cell) => Edit::Put(change.key, RowVersion::new(stamp, cell.clone())),
                None => Edit::Remove(change.key),
            }))?;
        Ok(())
    }

    /// Writes one commit's branch `changes` at branch clock `clock`, each
    /// row stamped with its own phase: one descent for the whole commit.
    pub(crate) fn apply_phased(&mut self, changes: &[RowChange], clock: u64) -> Result<(), Error> {
        self.0 = self
            .0
            .edit_batch(changes.iter().map(|change| match &change.after {
                Some(cell) => Edit::Put(
                    change.key,
                    RowVersion::new(phase_stamp(clock, change.phase), cell.clone()),
                ),
                None => Edit::Remove(change.key),
            }))?;
        Ok(())
    }
}
