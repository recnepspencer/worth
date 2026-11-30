//! The World's publication index of whole-Home frontiers, read as of a time.
//!
//! Every published composite commit is one frontier. A durable World records
//! each occurrence's attested time with the occurrence itself and rebuilds the
//! index from them, so it names every frontier ever published, pruned or not.

mod kernel;
mod ledger;

use worth_foundational::time::AttestedTime;

use crate::retention::frontier_pin::RetentionPortDenial;

pub(crate) use ledger::{FrontierLedger, PublishedFrontiers};

pub use kernel::{AsOfTimeDenial, FrontierEntry, FrontierOutOfSequence};

/// What one published frontier selected: the committed World occurrence, and
/// the digest of its durable record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublishedFrontierRoot {
    commit_ordinal: u64,
    occurrence_digest: Option<[u8; 32]>,
}

impl PublishedFrontierRoot {
    pub const fn new(commit_ordinal: u64, occurrence_digest: Option<[u8; 32]>) -> Self {
        Self {
            commit_ordinal,
            occurrence_digest,
        }
    }

    pub const fn commit_ordinal(self) -> u64 {
        self.commit_ordinal
    }

    /// Absent in a memory Home, which records no occurrence.
    pub const fn occurrence_digest(self) -> Option<[u8; 32]> {
        self.occurrence_digest
    }
}

/// One published whole-Home frontier and its latched time.
pub type PublishedFrontier = FrontierEntry<PublishedFrontierRoot>;

/// Every frontier a Home published, by attested time.
#[derive(Debug, Clone)]
pub struct HomeFrontierIndex {
    published: kernel::FrontierIndex<PublishedFrontierRoot>,
}

impl Default for HomeFrontierIndex {
    fn default() -> Self {
        Self {
            published: kernel::FrontierIndex::empty(),
        }
    }
}

impl HomeFrontierIndex {
    /// Publishes the next frontier. Times are comparable only under one clock
    /// source; within it, a clock that stepped back keeps the last time.
    pub fn publish(
        &mut self,
        sequence: u64,
        observed: AttestedTime,
        root: PublishedFrontierRoot,
    ) -> Result<(), FrontierOutOfSequence> {
        let epoch = observed.source().identity().value();
        self.published
            .publish(epoch, sequence, observed.unix_nanos(), root)
    }

    /// The frontier published last at or before `at`.
    ///
    /// Every frontier ever published is searched before `retained` is asked
    /// about the one found: pruning refuses an answer and never changes it.
    pub fn resolve_at_time(
        &self,
        at: AttestedTime,
        retained: impl Fn(&PublishedFrontier) -> bool,
    ) -> Result<&PublishedFrontier, AsOfTimeDenial> {
        let epoch = at.source().identity().value();
        self.published
            .resolve_at_time(epoch, at.unix_nanos(), retained)
    }
}

/// Why a World answers no whole-Home frontier at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontierAtTimeDenial {
    AsOf(AsOfTimeDenial),
    /// The Home's physical owner could not say which frontiers it retains.
    Retention(RetentionPortDenial),
}

use worth_execution::report::Disposition::{CorrectInput, Final};

crate::denial_report::world_denial_report!(FrontierAtTimeDenial, "frontier_at_time", {
    Self::AsOf(cause) => (
        "as_of",
        "The Home has no available frontier at the requested time.",
        (from cause)
    ),
    Self::Retention(cause) => (
        "retention",
        "The Home's retained frontiers could not be determined.",
        (from cause)
    ),
});

crate::denial_report::world_denial_report!(AsOfTimeDenial, "as_of_time", {
    Self::NoFrontierBeforeTime => (
        "no_frontier_before_time",
        "The Home published no frontier at or before the requested time.",
        (NotFound, CorrectInput)
    ),
    Self::IncomparableTimeEpoch => (
        "incomparable_time_epoch",
        "The requested time belongs to a clock epoch the Home never published under.",
        (InvalidInput, CorrectInput)
    ),
    Self::HistoryUnavailable { .. } => (
        "history_unavailable",
        "The frontier at the requested time is no longer retained.",
        (NotFound, Final)
    ),
});
