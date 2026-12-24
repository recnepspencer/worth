//! The four durability tiers and the receipts a commit returns.
//!
//! [`DurablyCommitted`] has no public constructor: the store mints one only
//! after WAL sync and durable publication of its manifest floor, so
//! holding one is proof of durability any upper layer can demand.

use worth_id::Stamp;

use crate::manifest::Coverage;
use crate::Error;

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

/// How strict receipts fence the durable WAL tail against the manifest.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TailFence {
    /// Advance the 2-slot ping-pong `durable_tail` watermark on every durable
    /// receipt so recovery refuses silent WAL truncation and read-only
    /// snapshots observe every receipt immediately.
    #[default]
    ManifestPinned,
    /// Rely on the WAL's power-loss full sync (`StrictFullSync`, satisfying
    /// `SealedWalReceipt` A1-A3) for per-commit receipts (1 WAL fsync total),
    /// advancing the durable watermark on `checkpoint`, `close`,
    /// `cover_archive_tail`, and on-demand [`crate::Store::fence_tail`].
    WalDurable,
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

    pub fn lsn(&self) -> Lsn {
        self.lsn
    }

    /// `(recovery epoch, LSN)`: never issued twice, even across crashes.
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }
}

fn mint<T>(pending: PendingCommit<T>, coverage: Coverage) -> Result<DurablyCommitted<T>, Error> {
    if !coverage.covers(pending.issuer, pending.lsn.get()) {
        return Err(Error::ForeignCommit);
    }
    Ok(DurablyCommitted {
        value: pending.value,
        lsn: pending.lsn,
        stamp: pending.stamp,
    })
}

/// An appended record without proof of durability. Only its issuing open
/// can upgrade it, even if a later cohort already flushed its bytes.
///
/// ```compile_fail,E0308
/// use worth_store::{DurablyCommitted, PendingCommit};
/// fn bypass(pending: PendingCommit<()>) -> DurablyCommitted<()> {
///     pending
/// }
/// ```
///
/// ```
/// use worth_store::{DurablyCommitted, Error, PendingCommit, Store};
/// fn upgrade(store: &Store, pending: PendingCommit<()>) -> Result<DurablyCommitted<()>, Error> {
///     Ok(store.make_durable(pending)?)
/// }
/// ```
#[must_use = "a pending commit may be lost on crash unless settled with Store::make_durable"]
#[derive(Debug, Eq, PartialEq)]
pub struct PendingCommit<T> {
    value: T,
    lsn: Lsn,
    stamp: Stamp,
    /// The open of the store that issued it (see `Store::make_durable`).
    issuer: u64,
}

impl<T> PendingCommit<T> {
    pub(crate) fn new(value: T, lsn: Lsn, stamp: Stamp, issuer: u64) -> Self {
        Self {
            value,
            lsn,
            stamp,
            issuer,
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

    /// Whether this commit was issued by the store open `issuer`.
    pub(crate) fn issued_by(&self, issuer: u64) -> bool {
        self.issuer == issuer
    }

    pub(crate) fn settle(self, coverage: Coverage) -> Result<DurablyCommitted<T>, Error> {
        mint(self, coverage)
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

/// The WAL reservation boundary, independent of the device's error code.
#[derive(Debug, Eq, PartialEq)]
pub enum AppendFailure {
    /// No position was assigned and the tail is untouched.
    Rejected(Error),
    /// Assignment mutated the tail. Recovery decides what survived.
    Uncertain(Error),
}

impl From<AppendFailure> for Error {
    fn from(failure: AppendFailure) -> Self {
        match failure {
            AppendFailure::Rejected(error) | AppendFailure::Uncertain(error) => error,
        }
    }
}
