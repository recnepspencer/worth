//! The four durability tiers and the receipts a commit returns.
//!
//! [`DurablyCommitted`] has no public constructor: the store mints one only
//! after the sync that makes its record survive power loss has completed, so
//! holding one is proof of durability any upper layer can demand.

use worth_id::{HomeId, RecoveryEpoch, Stamp};

/// How durable a commit must be before [`crate::Store::commit`] returns.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Durability {
    /// Written and flushed with a power-loss durable sync (`F_FULLFSYNC`).
    StrictFullSync,
    /// Written and flushed with an ordering barrier; durable where the
    /// platform's barrier is (Linux `fdatasync`), otherwise pending until the
    /// next full sync or checkpoint.
    BarrierSync,
    /// Written without a sync; durable at the next checkpoint.
    CheckpointSync,
    /// Kept in memory with no write or sync until a stronger commit or a
    /// checkpoint flushes it (gestures, drags, previews).
    MemoryOnly,
}

/// A log sequence number: the position of a record in the WAL.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Lsn(u64);

impl Lsn {
    /// Before the first record.
    pub const ZERO: Self = Self(0);

    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Proof that a value's record survives power loss.
#[derive(Debug, Eq, PartialEq)]
pub struct DurablyCommitted<T> {
    value: T,
    lsn: Lsn,
    stamp: Stamp,
}

impl<T> DurablyCommitted<T> {
    pub fn value(&self) -> &T {
        &self.value
    }

    pub fn into_value(self) -> T {
        self.value
    }

    pub fn lsn(&self) -> Lsn {
        self.lsn
    }

    /// `(recovery epoch, LSN)`: never issued twice, even across crashes.
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }
}

/// Mints the durability proof; called only after the promised sync returned.
pub(crate) fn mint<T>(value: T, lsn: Lsn, stamp: Stamp) -> DurablyCommitted<T> {
    DurablyCommitted { value, lsn, stamp }
}

/// A commit that is appended but not yet power-loss durable.
#[must_use = "a pending commit is lost on crash unless settled with Store::make_durable"]
#[derive(Debug, Eq, PartialEq)]
pub struct PendingCommit<T> {
    value: T,
    lsn: Lsn,
    stamp: Stamp,
    home: HomeId,
}

impl<T> PendingCommit<T> {
    pub(crate) fn new(value: T, lsn: Lsn, stamp: Stamp, home: HomeId) -> Self {
        Self {
            value,
            lsn,
            stamp,
            home,
        }
    }

    pub fn value(&self) -> &T {
        &self.value
    }

    pub fn lsn(&self) -> Lsn {
        self.lsn
    }

    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// Whether this commit was issued by the store `home` opened at `epoch`.
    pub(crate) fn issued_by(&self, home: HomeId, epoch: RecoveryEpoch) -> bool {
        self.home == home && self.stamp.epoch() == epoch
    }

    pub(crate) fn settle(self) -> DurablyCommitted<T> {
        mint(self.value, self.lsn, self.stamp)
    }
}

/// What a commit returns: proof of durability, or a pending receipt.
#[must_use]
#[derive(Debug, Eq, PartialEq)]
pub enum Commit<T> {
    Durable(DurablyCommitted<T>),
    Pending(PendingCommit<T>),
}

impl<T> Commit<T> {
    pub fn lsn(&self) -> Lsn {
        match self {
            Self::Durable(commit) => commit.lsn(),
            Self::Pending(commit) => commit.lsn(),
        }
    }

    pub fn stamp(&self) -> Stamp {
        match self {
            Self::Durable(commit) => commit.stamp(),
            Self::Pending(commit) => commit.stamp(),
        }
    }

    /// The durability proof, when the commit already has one.
    pub fn durable(self) -> Option<DurablyCommitted<T>> {
        match self {
            Self::Durable(commit) => Some(commit),
            Self::Pending(_) => None,
        }
    }
}
