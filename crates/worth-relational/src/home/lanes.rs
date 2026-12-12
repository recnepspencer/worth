//! Branch writer lanes: one exclusive lane per branch. An operation holds
//! the lanes of every branch its delta moves from deciding it (a commit's
//! fence) until readers can see it — staging, encoding, the sync its
//! branch asks for — so the next delta stages on visible state. Strict
//! single-branch commits share a bounded group-commit queue. They seal
//! before admission and wait without holding lanes. Their leader takes
//! the lanes of the group together.
//!
//! An operation on several branches (a merge, an adoption, a gesture's
//! open or close) takes their lanes in ascending [`BranchId`] order, all
//! before it decides its delta: two operations can only wait on each other
//! for a lane neither holds yet, so no cycle of waits — `merge(A -> B)`
//! against `merge(B -> A)` included — can form.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use worth_id::BranchId;

use super::Home;
use crate::commit::{lanes_of, DbRoot};
use crate::{ConflictReason, Error, ReadView};

/// One branch's lane: held or free.
#[derive(Default)]
struct Lane {
    held: Mutex<bool>,
    freed: Condvar,
}

impl Lane {
    fn state(&self) -> MutexGuard<'_, bool> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self) {
        let mut held = self.state();
        while *held {
            held = self
                .freed
                .wait(held)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *held = true;
    }

    fn release(&self) {
        *self.state() = false;
        self.freed.notify_one();
    }
}

#[derive(Default)]
struct Registered {
    lane: Arc<Lane>,
    /// Last published undo/redo, independent of fast-forward read validation.
    last_rewind: u64,
}

/// The lanes of a home's live branches.
#[derive(Default)]
pub(crate) struct Lanes {
    lanes: Mutex<BTreeMap<BranchId, Registered>>,
    /// One speculative merge across all branch pairs, independent of lane ownership.
    pub(super) preview: super::merge_inputs::PreviewSlot,
}

/// Lanes one operation holds, released when dropped — by a panic too.
pub(crate) struct LaneSet {
    held: Vec<(BranchId, Arc<Lane>)>,
}

impl Lanes {
    fn map(&self) -> MutexGuard<'_, BTreeMap<BranchId, Registered>> {
        self.lanes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the lanes of `branches` that `root` holds, ascending, waiting
    /// for each in turn. A branch it does not hold gets no lane, so the
    /// registry only ever holds lanes of branches that existed: no delta can
    /// move such a branch, and whatever decides one naming it refuses it.
    pub(super) fn acquire(&self, root: &DbRoot, branches: &[BranchId]) -> LaneSet {
        let mut set = LaneSet { held: Vec::new() };
        for branch in lanes_of(branches) {
            if !root.branches.contains_key(&branch) {
                continue;
            }
            let lane = Arc::clone(&self.map().entry(branch).or_default().lane);
            lane.take();
            set.held.push((branch, lane));
        }
        set
    }

    /// Called with the publication write lock and the branch lane held.
    pub(super) fn note_rewind(&self, branch: BranchId, lsn: u64) -> Result<(), Error> {
        let mut lanes = self.map();
        let lane = lanes.get_mut(&branch).ok_or(Error::Poisoned)?;
        lane.last_rewind = lsn;
        Ok(())
    }

    /// Forgets a deleted branch's lane. A holder keeps the lane it has;
    /// the branch's id is never reused, and a later acquire refuses it.
    pub(crate) fn retire(&self, branch: BranchId) {
        self.map().remove(&branch);
    }

    /// Lanes the registry holds now, idle or not.
    pub(crate) fn len(&self) -> usize {
        self.map().len()
    }
}

impl Home {
    /// The volatile epoch at the disclosed head. Pair it with the same
    /// publication as the view or refuse a concurrent head replacement.
    pub fn observation_epoch(&self, view: &ReadView) -> Result<u64, Error> {
        let root = self.shared.published.read().map_err(|_| Error::Poisoned)?;
        let branch = view.branch();
        if root.reference(branch)?.rewinds != view.root.reference(branch)?.rewinds {
            return Err(Error::Conflict(ConflictReason::ObservationUnavailable));
        }
        Ok(self
            .shared
            .lanes
            .map()
            .get(&branch)
            .map_or(0, |lane| lane.last_rewind))
    }
}

impl LaneSet {
    /// No lanes: a delta that moves no branch.
    pub(crate) fn none() -> Self {
        Self { held: Vec::new() }
    }

    /// Keep the registered lane identities, but cede ownership across a
    /// quorum wait. Even unwind must reacquire before LaneSet::drop.
    pub(super) fn outside<T>(&self, wait: impl FnOnce() -> T) -> T {
        struct Resume<'a>(&'a LaneSet);
        impl Drop for Resume<'_> {
            fn drop(&mut self) {
                for (_, lane) in &self.0.held {
                    lane.take();
                }
            }
        }
        for (_, lane) in self.held.iter().rev() {
            lane.release();
        }
        let _resume = Resume(self);
        wait()
    }

    /// The branches whose lanes are held.
    pub(crate) fn branches(&self) -> impl Iterator<Item = BranchId> + '_ {
        self.held.iter().map(|(branch, _)| *branch)
    }

    /// Whether every branch of `footprint` is held.
    pub(crate) fn covers(&self, footprint: &[BranchId]) -> bool {
        footprint
            .iter()
            .all(|branch| self.held.iter().any(|(held, _)| held == branch))
    }
}

impl Drop for LaneSet {
    fn drop(&mut self) {
        for (_, lane) in self.held.drain(..).rev() {
            lane.release();
        }
    }
}
