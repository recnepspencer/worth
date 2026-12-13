//! What a row holds: its fields and the stamp of the commit that wrote them.

use std::sync::Arc;

use worth_id::{usize_to_u64, CommitSeq, RecoveryEpoch, SchemaAspectId, Stamp};
use worth_ptree::Stamped;
use worth_value::Value;

use super::bundle::EntityBundle;

/// An aspect's fields. Shared, so a fork or an index copy never clones values.
pub(crate) type Cell = Arc<[Value]>;

pub(crate) fn cell(values: Vec<Value>) -> Cell {
    Arc::from(values)
}

/// One logical row: an aspect's fields and the stamp of the commit phase
/// that last wrote them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Atom {
    stamp: Stamp,
    cell: Cell,
}

impl Atom {
    pub(crate) fn new(stamp: Stamp, cell: Cell) -> Self {
        Self { stamp, cell }
    }

    pub(crate) fn stamp(&self) -> Stamp {
        self.stamp
    }

    pub(crate) fn cell(&self) -> &Cell {
        &self.cell
    }

    /// Whether two atoms are one version: one stamp and one cell, compared
    /// by pointer before by value.
    pub(crate) fn same(&self, other: &Atom) -> bool {
        self.stamp == other.stamp
            && (Arc::ptr_eq(&self.cell, &other.cell) || self.cell == other.cell)
    }
}

/// One entry of the row tree. A branch entity's application aspects share
/// one [`EntityBundle`] at its presence key; every other row (relational's
/// own clusters, home and volatile rows) is one cell.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RowVersion {
    Cell { stamp: Stamp, cell: Cell },
    Bundle(Arc<EntityBundle>),
}

impl RowVersion {
    /// The fields this entry holds for `aspect`, lent in place: a cell's
    /// own, whatever the aspect, or the bundle's aspect.
    pub(crate) fn cell_of(&self, aspect: SchemaAspectId) -> Option<&Cell> {
        match self {
            Self::Cell { cell, .. } => Some(cell),
            Self::Bundle(bundle) => bundle.cell(aspect),
        }
    }
}

impl Stamped for RowVersion {
    fn stamp(&self) -> Stamp {
        match self {
            Self::Cell { stamp, .. } => *stamp,
            Self::Bundle(bundle) => bundle.newest(),
        }
    }

    fn atoms(&self) -> u64 {
        match self {
            Self::Cell { .. } => 1,
            Self::Bundle(bundle) => usize_to_u64(bundle.len()),
        }
    }
}

/// The phase of a commit that wrote a branch row. A commit writes its
/// authored rows in phase [`AUTHORED`], then the derived outputs settled
/// from them in phases starting at [`OUTPUTS`], so each has its own stamp and a
/// long-lived dependency graph can take each as its own commit.
pub(crate) type Phase = u16;

/// The phase of the rows an action writes itself.
pub(crate) const AUTHORED: Phase = 0;

/// First output phase. Scalar chains share one phase. Emitted subjects
/// settle over the fields published privately by the preceding phase.
pub(crate) const OUTPUTS: Phase = 1;

/// Reserved: the stamp a branch's dependency graph takes when a checkpoint
/// moves it onto the flushed copy of the same rows, after every phase of
/// its commit and before the next commit's first.
pub(crate) const REPOINTED: Phase = Phase::MAX;

/// A branch's own logical clock and a phase within that commit as a stamp.
/// Branch rows are stamped by the branch clock, never by the home's commit
/// sequence, so a branch's rows do not depend on what other branches
/// committed meanwhile; phases order the action's writes before its
/// outputs within one commit.
pub(crate) fn phase_stamp(clock: u64, phase: Phase) -> Stamp {
    Stamp::new(
        RecoveryEpoch::FIRST,
        CommitSeq::new(clock << Phase::BITS | u64::from(phase)),
    )
}
