//! The derived state of every branch head in a root. A branch's entry is
//! its head's long-lived graph, or the plain-data parts a checkpoint left
//! for it. Unaffected commits and moves carry cold parts forward without
//! hydration. A branch with neither rebuilds its graph from its rows when
//! it next settles. An entry is only used at the head it was made for.

use std::collections::BTreeMap;

use worth_id::{BranchId, CommitId};

use super::advance::advance;
use super::parts::ColdParts;
use super::state::DerivedState;
use crate::rows::{phase_stamp, RowChange, RowSpace};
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
        parts: ColdParts,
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
    pub(super) fn from_entries(
        entries: impl IntoIterator<Item = (BranchId, BranchDerived)>,
    ) -> Self {
        Self {
            branches: entries.into_iter().collect(),
        }
    }

    pub(crate) fn entry(&self, branch: BranchId) -> Option<&BranchDerived> {
        self.branches.get(&branch)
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
        match self.kept_at(schema, branch, head, rows)? {
            Some(state) => Ok(state),
            None => DerivedState::rebuilt(schema, rows),
        }
    }

    /// Only skip graph work when the exact cold head has no pending or
    /// affected targets. Staging and the writer fence each recheck this
    /// because they can see a different head than the seal saw.
    pub(crate) fn stays_cold(
        &self,
        schema: &Schema,
        branch: BranchId,
        head: CommitId,
        changes: &[RowChange],
    ) -> Result<bool, Error> {
        match self.entry(branch) {
            Some(BranchDerived::Cold { head: at, parts }) if *at == head && !parts.deferred => {
                parts.tree.summary().unaffected(schema, changes)
            }
            _ => Ok(false),
        }
    }

    /// Carry unaffected parts to the new head. The caller advances their
    /// revision for the destination rows without changing any read stamp.
    fn carry_cold(
        &mut self,
        schema: &Schema,
        branch: BranchId,
        (from, to): (CommitId, CommitId),
        changes: &[RowChange],
    ) -> Result<Option<&mut ColdParts>, Error> {
        if self.stays_cold(schema, branch, from, changes)?
            && let Some(BranchDerived::Cold { head, parts }) = self.branches.get_mut(&branch)
        {
            *head = to;
            return Ok(Some(parts));
        }
        Ok(None)
    }

    /// `branch` moved by a commit from `from` (rows `rows`) to `to`
    /// without settling. Advance the cold head in place when possible.
    /// Only live graphs are also retained with the commit.
    pub(crate) fn advanced(
        &mut self,
        schema: &Schema,
        branch: BranchId,
        (from, to): (CommitId, CommitId),
        rows: &RowSpace,
        (changes, clock): (&[RowChange], u64),
    ) -> Result<Option<DerivedState>, Error> {
        if let Some(parts) = self.carry_cold(schema, branch, (from, to), changes)? {
            if let Some(phase) = changes.iter().map(|change| change.phase).max() {
                parts.revision = phase_stamp(clock, phase);
            }
            return Ok(None);
        }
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

    /// The state of `branch` at `head` (rows `rows`) when one was kept,
    /// live or checkpointed; never a rebuilt one.
    pub(crate) fn kept_at(
        &self,
        schema: &Schema,
        branch: BranchId,
        head: CommitId,
        rows: &RowSpace,
    ) -> Result<Option<DerivedState>, Error> {
        Ok(match self.branches.get(&branch) {
            Some(BranchDerived::Live { head: at, state }) if *at == head => Some(state.clone()),
            Some(BranchDerived::Cold { head: at, parts }) if *at == head => {
                Some(parts.hydrated(schema, rows)?)
            }
            _ => None,
        })
    }

    /// `branch` moved from `from` (rows `before`) to `to` (rows `after`,
    /// differing by `changes`) to a commit that kept no state: the kept
    /// state of `from` moved over the difference, or none.
    pub(crate) fn rewound(
        &mut self,
        schema: &Schema,
        branch: BranchId,
        (from, to): (CommitId, CommitId),
        (before, after): (&RowSpace, &RowSpace),
        changes: &[RowChange],
    ) -> Result<(), Error> {
        if let Some(parts) = self.carry_cold(schema, branch, (from, to), changes)? {
            parts.revision = super::rewind::moved_revision(parts.revision, after);
            return Ok(());
        }
        match self.kept_at(schema, branch, from, before)? {
            Some(state) => {
                let moved = super::rewind::rewound(state, schema, after, changes)?;
                self.set(branch, to, moved);
            }
            None => self.forget(branch),
        }
        Ok(())
    }

    pub(crate) fn forget(&mut self, branch: BranchId) {
        self.branches.remove(&branch);
    }

    /// Sets `branch`'s entry to one staged elsewhere, or removes it.
    pub(crate) fn put(&mut self, branch: BranchId, entry: Option<BranchDerived>) {
        match entry {
            Some(entry) => self.branches.insert(branch, entry),
            None => self.branches.remove(&branch),
        };
    }

    /// The heads holding only `branch`'s entry: a scratch a stage moves
    /// one branch on without cloning every other branch's.
    pub(crate) fn only(&self, branch: BranchId) -> Self {
        Self::from_entries(self.entry(branch).cloned().map(|entry| (branch, entry)))
    }
}
