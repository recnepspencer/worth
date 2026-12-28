//! Acquire every affected branch in ascending [`BranchId`] order before deciding
//! and hold through sync and visibility. Opposing merges cannot deadlock. Queued
//! actions wait without lanes until their leader acquires the entire set.

use super::Home;
use std::{
    collections::BTreeMap,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};
use worth_id::BranchId;
use worth_relational::{lanes_of, ConflictReason, DbRoot, Error, ReadView};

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
    /// One speculative merge across all branch pairs, independent of lane ownership.
    pub(super) preview: super::merge_inputs::PreviewSlot,
    pub(super) rehearsal: super::merge_rehearsal::RehearsalSlot,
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
impl Home {
    /// The volatile epoch at the disclosed head. Pair it with the same
    /// publication as the view or refuse a concurrent head replacement.
    pub fn observation_epoch(&self, view: &ReadView) -> Result<u64, Error> {
        let root = self.shared.published.read().map_err(|_| Error::Poisoned)?;
        let reference = root.reference(view.branch())?;
        if reference.rewinds != view.rewinds()? {
            return Err(Error::Conflict(ConflictReason::ObservationUnavailable));
        }
        Ok(reference.undo_rewinds)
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
