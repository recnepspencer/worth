//! The derived state of every branch head in a root. A branch's entry is
//! its head's long-lived graph, or the plain-data parts a checkpoint left
//! for it, hydrated on first use; a branch with neither rebuilds its graph
//! from its rows when it next settles. An entry is only ever used at the
//! head it was made for.

use std::collections::BTreeMap;

use worth_id::{BranchId, CommitId};

use super::advance::advance;
use super::persist::DerivedParts;
use super::state::DerivedState;
use crate::pages::Spilled;
use crate::rows::{RowChange, RowSpace};
use crate::schema::Schema;
use crate::Error;

/// One branch head's derived state.
#[derive(Clone)]
pub(crate) enum BranchDerived {
    Live {
        head: CommitId,
        state: DerivedState,
    },
    /// Settled parts a checkpoint persisted, not yet hydrated.
    Cold {
        head: CommitId,
        parts: Spilled<DerivedParts>,
    },
}

impl BranchDerived {
    pub(crate) fn head(&self) -> CommitId {
        match self {
            Self::Live { head, .. } | Self::Cold { head, .. } => *head,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct DerivedHeads {
    branches: BTreeMap<BranchId, BranchDerived>,
}

impl DerivedHeads {
    pub(crate) fn from_entries(
        entries: impl IntoIterator<Item = (BranchId, BranchDerived)>,
    ) -> Self {
        Self {
            branches: entries.into_iter().collect(),
        }
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (&BranchId, &BranchDerived)> {
        self.branches.iter()
    }

    /// The derived state of `branch` at `head`, whose rows are `rows`:
    /// the live graph, the checkpoint's parts hydrated, or a graph rebuilt
    /// to settle every output again.
    pub(crate) fn state_at(
        &self,
        schema: &Schema,
        branch: BranchId,
        head: CommitId,
        rows: &RowSpace,
    ) -> Result<DerivedState, Error> {
        match self.branches.get(&branch) {
            Some(BranchDerived::Live { head: at, state }) if *at == head => Ok(state.clone()),
            Some(BranchDerived::Cold { head: at, parts }) if *at == head => {
                DerivedState::hydrated(schema, rows, parts.load()?.as_ref())
            }
            _ => DerivedState::rebuilt(schema, rows),
        }
    }

    /// `branch` moved by a commit from `from` (rows `rows`) to `to`
    /// without settling: the head's state advanced over `changes` when it
    /// has one, which is also returned to retain with the commit.
    pub(crate) fn advanced(
        &mut self,
        schema: &Schema,
        branch: BranchId,
        (from, to): (CommitId, CommitId),
        rows: &RowSpace,
        (changes, clock): (&[RowChange], u64),
    ) -> Result<Option<DerivedState>, Error> {
        let state = match self.branches.get(&branch) {
            Some(entry) if entry.head() == from => self.state_at(schema, branch, from, rows)?,
            _ => {
                self.branches.remove(&branch);
                return Ok(None);
            }
        };
        let state = advance(state, schema, rows, changes, clock)?;
        self.set(branch, to, state.clone());
        Ok(Some(state))
    }

    pub(crate) fn set(&mut self, branch: BranchId, head: CommitId, state: DerivedState) {
        self.branches
            .insert(branch, BranchDerived::Live { head, state });
    }

    /// `branch`'s head moved to `head` by undo, redo or fast-forward: the
    /// state that commit retained, if it still has one.
    pub(crate) fn moved(
        &mut self,
        branch: BranchId,
        head: CommitId,
        retained: Option<&DerivedState>,
    ) {
        match retained {
            Some(state) => self.set(branch, head, state.clone()),
            None => {
                self.branches.remove(&branch);
            }
        }
    }

    /// A fork shares its parent's state, forked in O(1).
    pub(crate) fn fork(&mut self, from: BranchId, branch: BranchId) {
        if let Some(entry) = self.branches.get(&from).cloned() {
            self.branches.insert(branch, entry);
        }
    }

    pub(crate) fn forget(&mut self, branch: BranchId) {
        self.branches.remove(&branch);
    }
}
