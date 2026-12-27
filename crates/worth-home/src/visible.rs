//! Advancing the root readers see, under the home lane, and waiting for a
//! delta to be shown (see [`super::shown`]).

use std::sync::{Arc, MutexGuard};

use worth_id::BranchId;

use super::lanes::LaneSet;
use super::posture::notify_all;
use super::shown::{Publication, Shown};
use super::{Home, WorkLaneMask, Writer};
use crate::Error;
use worth_relational::DbRoot;

/// The roots one step of [`Shown`] reads: what readers see now, and the
/// writer's newest.
type Roots<'a> = (&'a Arc<DbRoot>, &'a Arc<DbRoot>);

impl Home {
    /// Runs one step of the shown queue under the home lane `writer` and
    /// publishes the root it answers, waking every waiter.
    pub(super) fn show(
        &self,
        writer: &mut Writer,
        wakes: &mut Vec<worth_signal::Wakes>,
        step: impl FnOnce(&mut Shown, Roots<'_>) -> Result<Option<Publication>, Error>,
    ) -> Result<(), Error> {
        let published = self.root()?;
        let Writer { shown, root, .. } = writer;
        if let Some(next) = step(shown, (&published, root))? {
            self.install(next, shown.installed_events(), wakes)?;
            self.shared.shown.notify_all();
        }
        Ok(())
    }

    /// Only a receipt from the store can advance strict readiness.
    pub(super) fn synced_through(
        &self,
        proof: &worth_store::DurablyCommitted<()>,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) -> Result<(), Error> {
        let mut writer = self.writer()?;
        self.show(&mut writer, wakes, |shown, roots| {
            shown.synced(proof.lsn().get(), roots)
        })
        .inspect_err(|_| self.poison_writer(&mut writer))?;
        // Deltas already shown can become durable with no root to install.
        wakes.extend(self.publish_lanes(WorkLaneMask::LOG));
        Ok(())
    }

    /// Wait for a specific delta or a prefix, stopping on poison.
    pub(super) fn await_shown(&self, ready: impl Fn(&Shown) -> bool) -> Result<(), Error> {
        let mut writer = self.shared.writer.lock().map_err(|_| Error::Poisoned)?;
        loop {
            if self
                .shared
                .poisoned
                .load(std::sync::atomic::Ordering::Acquire)
            {
                return Err(Error::Poisoned);
            }
            if ready(&writer.shown) {
                return Ok(());
            }
            writer = self
                .shared
                .shown
                .wait(writer)
                .map_err(|_| Error::Poisoned)?;
        }
    }

    /// Waits until every appended delta is shown, so readers see the
    /// writer's root itself, and answers the writer: a branch it holds has
    /// a lane once the guard is dropped.
    pub(super) fn await_all_shown(&self) -> Result<MutexGuard<'_, Writer>, Error> {
        let mut writer = self.shared.writer.lock().map_err(|_| Error::Poisoned)?;
        loop {
            if self
                .shared
                .poisoned
                .load(std::sync::atomic::Ordering::Acquire)
            {
                return Err(Error::Poisoned);
            }
            if writer.shown.is_empty() {
                return Ok(writer);
            }
            writer = self
                .shared
                .shown
                .wait(writer)
                .map_err(|_| Error::Poisoned)?;
        }
    }

    /// Fence admission before unlocking. Recovery owns the suffix, while
    /// readers retain the visible head including independent speculative work.
    pub(super) fn poison_writer(&self, writer: &mut Writer) {
        self.shared
            .poisoned
            .store(true, std::sync::atomic::Ordering::Release);
        if let Ok(visible) = self.root() {
            writer.root = visible;
            writer.shown = Shown::default();
            writer.since_checkpoint = None;
        }
        self.shared.shown.notify_all();
    }

    /// Sync and unwind failures arrive after the writer was released.
    pub(super) fn poisoned_by(&self, failed: Error) -> Error {
        let mut writer = self
            .shared
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.poison_writer(&mut writer);
        failed
    }

    /// Takes the lanes of `branches` (see [`super::lanes`]), each of which
    /// readers must see: a branch whose fork is not shown yet has no lane.
    pub(super) fn lanes(&self, branches: &[BranchId]) -> Result<LaneSet, Error> {
        let lanes = self.shared.lanes.acquire(&*self.root()?, branches);
        // A branch deleted while its lane was awaited keeps no lane.
        let now = self.root()?;
        for branch in lanes.branches() {
            if !now.branches.contains_key(&branch) {
                self.shared.lanes.retire(branch);
            }
        }
        Ok(lanes)
    }

    /// Releases `lanes` once their delta is shown, forgetting the lanes of
    /// branches it removed. A poisoned root keeps them: nothing commits on
    /// a poisoned home.
    pub(super) fn release_lanes(&self, lanes: LaneSet, wakes: Vec<worth_signal::Wakes>) {
        let held: Vec<BranchId> = lanes.branches().collect();
        drop(lanes);
        if !held.is_empty()
            && let Ok(now) = self.root()
        {
            for branch in held {
                if !now.branches.contains_key(&branch) {
                    self.shared.lanes.retire(branch);
                }
            }
        }
        // A callback can need any released lane, including via a queued leader.
        notify_all(wakes);
    }

    /// Branch lanes the home keeps now, idle or held.
    pub fn branch_lanes(&self) -> usize {
        self.shared.lanes.len()
    }

    /// Deltas appended to the WAL that readers cannot see yet: each waits
    /// for its own branch's sync, or behind an earlier home-row write.
    pub fn unshown_deltas(&self) -> Result<usize, Error> {
        Ok(self.writer()?.shown.len())
    }
}
