//! What a row holds: its fields and the stamp of the commit that wrote them.

use std::sync::Arc;

use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_ptree::Stamped;
use worth_value::Value;

/// An aspect's fields. Shared, so a fork or an index copy never clones values.
pub(crate) type Cell = Arc<[Value]>;

pub(crate) fn cell(values: Vec<Value>) -> Cell {
    Arc::from(values)
}

/// One stored row: its fields and the stamp that last wrote it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RowVersion {
    stamp: Stamp,
    cell: Cell,
}

impl RowVersion {
    pub(crate) fn new(stamp: Stamp, cell: Cell) -> Self {
        Self { stamp, cell }
    }

    pub(crate) fn stamp(&self) -> Stamp {
        self.stamp
    }

    pub(crate) fn cell(&self) -> &Cell {
        &self.cell
    }
}

impl Stamped for RowVersion {
    fn stamp(&self) -> Stamp {
        self.stamp
    }
}

/// A branch's own logical clock as a stamp. Branch rows are stamped by the
/// branch clock, never by the home's commit sequence, so a branch's rows do
/// not depend on what other branches committed meanwhile.
pub(crate) fn branch_stamp(clock: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(clock))
}
