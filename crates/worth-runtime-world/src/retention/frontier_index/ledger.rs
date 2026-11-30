//! One World's live publication index and the clock that stamps it.

use std::sync::{Mutex, MutexGuard, OnceLock};

use worth_foundational::time::AttestedTime;

use super::{
    AsOfTimeDenial, FrontierOutOfSequence, HomeFrontierIndex, PublishedFrontier,
    PublishedFrontierRoot,
};
use crate::lifecycle::RuntimeWorldClock;

/// The frontiers one World published.
///
/// A publication its clock could not time keeps the last attested time, as one
/// whose clock stepped back does, so a later time never misses it. Before the
/// first attested time there is none to keep and it is left out of the index.
#[derive(Debug, Default)]
pub(crate) struct PublishedFrontiers {
    index: HomeFrontierIndex,
    attested: Option<AttestedTime>,
    newest: Option<u64>,
}

impl PublishedFrontiers {
    /// Appends a committed frontier at `sequence`, its owner's publication order.
    pub(crate) fn record(
        &mut self,
        sequence: u64,
        observed: Option<AttestedTime>,
        root: PublishedFrontierRoot,
    ) -> Result<(), FrontierOutOfSequence> {
        if self.newest.is_some_and(|newest| sequence <= newest) {
            return Err(FrontierOutOfSequence);
        }
        self.attested = observed.or(self.attested);
        if let Some(attested) = self.attested {
            self.index.publish(sequence, attested, root)?;
        }
        self.newest = Some(sequence);
        Ok(())
    }

    /// The frontier at `at`, when it is the newest publication or `pinned`.
    fn resolve_at_time(
        &self,
        at: AttestedTime,
        pinned: impl Fn(u64) -> bool,
    ) -> Result<&PublishedFrontier, AsOfTimeDenial> {
        self.index.resolve_at_time(at, |frontier| {
            self.newest == Some(frontier.sequence()) || pinned(frontier.sequence())
        })
    }
}

/// The publication owner appends here as it commits each frontier. A reader
/// sees a frontier exactly when its publication is committed.
#[derive(Debug, Default)]
pub(crate) struct FrontierLedger {
    clock: OnceLock<RuntimeWorldClock>,
    published: Mutex<PublishedFrontiers>,
}

impl FrontierLedger {
    /// Installed once, when the World that owns this ledger is constructed.
    pub(crate) fn install_clock(&self, clock: RuntimeWorldClock) {
        let _ = self.clock.set(clock);
    }

    /// The wall reading a publication records. A clock without one never
    /// refuses the publication.
    pub(crate) fn observe(&self) -> Option<AttestedTime> {
        self.clock.get()?.wall()
    }

    pub(crate) fn record(
        &self,
        sequence: u64,
        observed: Option<AttestedTime>,
        root: PublishedFrontierRoot,
    ) {
        self.lock()
            .record(sequence, observed, root)
            .expect("the publication owner commits frontiers in sequence");
    }

    /// Appends a committed frontier after every one already recorded.
    pub(crate) fn record_next(&self, observed: Option<AttestedTime>, root: PublishedFrontierRoot) {
        let mut published = self.lock();
        let next = published.newest.map_or(1, |newest| newest + 1);
        published
            .record(next, observed, root)
            .expect("the next sequence follows the newest");
    }

    /// Replaces the index with the one a reopened Home recovered.
    pub(crate) fn install_recovered(&self, recovered: PublishedFrontiers) {
        *self.lock() = recovered;
    }

    pub(crate) fn resolve_at_time(
        &self,
        at: AttestedTime,
        pinned: impl Fn(u64) -> bool,
    ) -> Result<PublishedFrontier, AsOfTimeDenial> {
        self.lock().resolve_at_time(at, pinned).copied()
    }

    fn lock(&self) -> MutexGuard<'_, PublishedFrontiers> {
        self.published
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
