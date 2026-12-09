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

/// The phase of a commit that wrote a branch row. A commit writes its
/// authored rows in phase [`AUTHORED`], then each round of derived outputs
/// settled from them in the next phase, so every round has its own stamp
/// and a long-lived dependency graph can take each round as its own commit.
pub(crate) type Phase = u16;

/// The phase of the rows an action writes itself.
pub(crate) const AUTHORED: Phase = 0;

/// Reserved: the stamp a branch's dependency graph takes when a checkpoint
/// moves it onto the flushed copy of the same rows, after every phase of
/// its commit and before the next commit's first.
pub(crate) const REPOINTED: Phase = Phase::MAX;

/// A branch's own logical clock and a phase within that commit as a stamp.
/// Branch rows are stamped by the branch clock, never by the home's commit
/// sequence, so a branch's rows do not depend on what other branches
/// committed meanwhile; phases order the rounds within one commit.
pub(crate) fn phase_stamp(clock: u64, phase: Phase) -> Stamp {
    Stamp::new(
        RecoveryEpoch::FIRST,
        CommitSeq::new(clock << Phase::BITS | u64::from(phase)),
    )
}
