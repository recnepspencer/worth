//! Branch writer lanes: one exclusive lane per branch. An operation holds
//! the lanes of every branch its delta moves from deciding it (a commit's
//! fence) until readers can see it — staging, encoding, the sync its
//! branch asks for — so two branches never wait on each other, and a
//! branch's next delta always stages on state the last one left visible.
//! A commit is sealed before it takes any lane.
//!
//! An operation on several branches (a merge, an adoption, a gesture's
//! open or close) takes their lanes in ascending [`BranchId`] order, all
//! before it decides its delta: two operations can only wait on each other
//! for a lane neither holds yet, so no cycle of waits — `merge(A -> B)`
//! against `merge(B -> A)` included — can form.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use worth_id::BranchId;

use crate::commit::{lanes_of, DbRoot};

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

/// The lanes of a home's live branches.
#[derive(Default)]
pub(crate) struct Lanes {
    lanes: Mutex<BTreeMap<BranchId, Arc<Lane>>>,
}

/// Lanes one operation holds, released when dropped — by a panic too.
pub(crate) struct LaneSet {
    held: Vec<(BranchId, Arc<Lane>)>,
}

impl Lanes {
    fn map(&self) -> MutexGuard<'_, BTreeMap<BranchId, Arc<Lane>>> {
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
            let lane = Arc::clone(self.map().entry(branch).or_default());
            lane.take();
            set.held.push((branch, lane));
        }
        set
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

impl LaneSet {
    /// No lanes: a delta that moves no branch.
    pub(crate) fn none() -> Self {
        Self { held: Vec::new() }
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
