//! The one refusal type of `worth-store`.

use std::fmt;
use std::io;

use worth_id::{ErrorSpec, HomeId, RefusalKind};

/// A primitive operation on a [`crate::Media`], named in refusals and fault plans.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum MediaOp {
    Lock,
    Read,
    Write,
    Append,
    Sync,
    SyncNamespace,
    AtomicReplace,
    Truncate,
    Remove,
    List,
    Stat,
}

/// Which budget of a [`crate::StorageBudgetEnvelope`] a request would overrun.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum BudgetResource {
    Resident,
    Pinned,
    Dirty,
    WalTail,
}

/// Why a storage operation refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// The operating system refused a media operation.
    Media {
        op: MediaOp,
        name: String,
        kind: io::ErrorKind,
        detail: String,
    },
    /// A named artifact does not exist.
    NotFound { name: String },
    /// A name would leave the media root or is not a plain relative path.
    InvalidName { name: String, reason: &'static str },
    /// Another writer holds the media's mutation lock.
    WriterLocked,
    /// The media crashed (a fault plan fired); reopen it to recover.
    Crashed,
    /// A durable artifact failed validation.
    Corrupt {
        name: String,
        offset: u64,
        reason: &'static str,
    },
    /// The media belongs to another home.
    ForeignHome { expected: HomeId, found: HomeId },
    /// A seeded open found media that already holds a store.
    SeedOverHistory,
    /// A configuration value is outside its legal range.
    InvalidConfig { reason: &'static str },
    /// A request would overrun one budget of the storage envelope.
    BudgetExceeded {
        resource: BudgetResource,
        requested: u64,
        limit: u64,
    },
    /// Every frame of a cache shard is pinned; the probe gave up.
    CacheSaturated { shard: usize, probes: usize },
    /// A page reference names a slot that has since been reused.
    StaleGeneration {
        slot: u64,
        presented: u64,
        current: u64,
    },
    /// A page reference names a slot that holds no live page.
    PageMissing { slot: u64, generation: u64 },
    /// A record or page is larger than its frame can carry.
    TooLarge { bytes: u64, limit: u64 },
    /// A pending commit was issued by another store or recovery epoch.
    ForeignCommit,
    /// A checkpoint names records the WAL has not assigned yet.
    CheckpointAhead { through: u64, last: u64 },
    /// A checkpoint was requested below the one already published.
    CheckpointBehind { through: u64, checkpointed: u64 },
    /// A blob is not stored.
    BlobMissing { blob: String },
    /// A chunk's bytes no longer hash to its name.
    ChunkCorrupt { chunk: String },
    /// A staging lease is unknown or already closed.
    LeaseMissing { lease: u64 },
    /// A seek before the start of a blob.
    SeekBeforeStart,
    /// A root pin transition refused.
    PinRefused { reason: &'static str },
    /// A durable write failed earlier; the store refuses further writes until reopened.
    Poisoned,
    /// A full sync returned without power-loss durability, so nothing it
    /// covered may be reported durable.
    FullSyncUnavailable { name: String },
    /// A stamp or identity counter would wrap.
    Exhausted,
}

impl Error {
    pub(crate) fn io(op: MediaOp, name: &str, error: &io::Error) -> Self {
        if error.kind() == io::ErrorKind::NotFound {
            return Self::NotFound {
                name: name.to_owned(),
            };
        }
        Self::Media {
            op,
            name: name.to_owned(),
            kind: error.kind(),
            detail: error.to_string(),
        }
    }

    pub(crate) fn corrupt(name: &str, offset: u64, reason: &'static str) -> Self {
        Self::Corrupt {
            name: name.to_owned(),
            offset,
            reason,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Media { op, name, detail, .. } => write!(
                f,
                "media {op:?} on `{name}` failed: {detail}; check the device and its permissions, then reopen the store"
            ),
            Self::NotFound { name } => write!(f, "`{name}` does not exist on the media"),
            Self::InvalidName { name, reason } => write!(
                f,
                "`{name}` is not a storage name ({reason}); use a relative path of lowercase segments"
            ),
            Self::WriterLocked => f.write_str(
                "another writer holds this store's mutation lock; close it before opening a second writer",
            ),
            Self::Crashed => f.write_str("the media crashed; reopen the store to run recovery"),
            Self::Corrupt { name, offset, reason } => write!(
                f,
                "`{name}` is corrupt at byte {offset}: {reason}; restore it from a replica or run scrub"
            ),
            Self::ForeignHome { expected, found } => write!(
                f,
                "the media holds home {found} but home {expected} was requested; open the media that belongs to this home"
            ),
            Self::SeedOverHistory => write!(
                f,
                "the media already holds a store; seed a store only onto empty media"
            ),
            Self::InvalidConfig { reason } => write!(f, "invalid store configuration: {reason}"),
            Self::BudgetExceeded { resource, requested, limit } => write!(
                f,
                "{requested} bytes would overrun the {resource:?} budget of {limit} bytes; release pins, checkpoint, or raise the StorageBudgetEnvelope"
            ),
            Self::CacheSaturated { shard, probes } => write!(
                f,
                "cache shard {shard} has no evictable frame after {probes} probes; release pinned pages or checkpoint dirty ones"
            ),
            Self::StaleGeneration { slot, presented, current } => write!(
                f,
                "page slot {slot} is at generation {current}, but generation {presented} was presented; the page was reclaimed, so re-read the current root"
            ),
            Self::PageMissing { slot, generation } => write!(
                f,
                "page slot {slot} generation {generation} holds no live page; it was never written or was reclaimed"
            ),
            Self::TooLarge { bytes, limit } => write!(
                f,
                "{bytes} bytes exceed the {limit}-byte limit; split the value or store it as a blob"
            ),
            Self::ForeignCommit => f.write_str(
                "the pending commit belongs to another store or recovery epoch; re-read the recovered state",
            ),
            Self::CheckpointAhead { through, last } => write!(
                f,
                "a checkpoint through LSN {through} was requested but the WAL ends at {last}; checkpoint only committed records"
            ),
            Self::CheckpointBehind { through, checkpointed } => write!(
                f,
                "a checkpoint through LSN {through} was requested but LSN {checkpointed} is already checkpointed; checkpoints only move forward"
            ),
            Self::BlobMissing { blob } => write!(f, "blob {blob} is not stored"),
            Self::ChunkCorrupt { chunk } => write!(
                f,
                "chunk {chunk} no longer matches its content hash and was quarantined; restore the blob from its source"
            ),
            Self::LeaseMissing { lease } => write!(
                f,
                "staging lease {lease} is unknown or closed; start a new writer"
            ),
            Self::SeekBeforeStart => f.write_str("a seek would move before the start of the blob"),
            Self::PinRefused { reason } => write!(f, "root pin refused: {reason}"),
            Self::Poisoned => f.write_str(
                "an earlier media write or sync failed, so the store refuses every operation; reopen it to recover",
            ),
            Self::FullSyncUnavailable { name } => write!(
                f,
                "a full sync of `{name}` did not reach power-loss durability"
            ),
            Self::Exhausted => f.write_str("a storage counter is exhausted; open a new recovery epoch"),
        }
    }
}

impl std::error::Error for Error {}

/// A resubmitted request could succeed once the condition clears.
const RETRY: bool = true;
/// The same request keeps failing until the caller or operator acts.
const FINAL: bool = false;

/// One row of the [`Error::spec`] table. Every storage refusal is
/// S8-safe: it reports the store's own state, never a row a principal may
/// not observe.
const fn row(
    code: &'static str,
    kind: RefusalKind,
    retryable: bool,
    http_status: u16,
    fix_hint: &'static str,
) -> ErrorSpec {
    ErrorSpec {
        code,
        kind,
        retryable,
        s8_oracle_safe: true,
        http_status,
        fix_hint,
    }
}

impl Error {
    /// The stable facts of this refusal: its code, whether a retry can
    /// succeed, its S8 posture, its HTTP status and a fix hint.
    #[rustfmt::skip]
    pub const fn spec(&self) -> ErrorSpec {
        use RefusalKind::{Conflict, Internal, NotFound, Unavailable, Validation};
        match self {
            Self::Media { .. } => row("STORE_MEDIA", Internal, FINAL, 500, "Check the device and its permissions, then reopen the store."),
            Self::NotFound { .. } => row("STORE_NOT_FOUND", NotFound, FINAL, 404, "Name an artifact that exists on the media."),
            Self::InvalidName { .. } => row("STORE_INVALID_NAME", Validation, FINAL, 422, "Use a relative path of lowercase segments."),
            Self::WriterLocked => row("STORE_WRITER_LOCKED", Conflict, RETRY, 423, "Retry once the other writer has closed the store."),
            Self::Crashed => row("STORE_CRASHED", Internal, FINAL, 503, "Reopen the store to run recovery."),
            Self::Corrupt { .. } => row("STORE_CORRUPT", Internal, FINAL, 500, "Restore the artifact from a replica or run scrub."),
            Self::ForeignHome { .. } => row("STORE_FOREIGN_HOME", Validation, FINAL, 409, "Open the media that belongs to this home."),
            Self::SeedOverHistory => row("STORE_SEED_OVER_HISTORY", Validation, FINAL, 409, "Seed a store only onto empty media."),
            Self::InvalidConfig { .. } => row("STORE_INVALID_CONFIG", Validation, FINAL, 422, "Correct the configuration value the message names."),
            Self::BudgetExceeded { .. } => row("STORE_BUDGET_EXCEEDED", Unavailable, RETRY, 503, "Retry after pins are released or a checkpoint runs, or raise the budget."),
            Self::CacheSaturated { .. } => row("STORE_CACHE_SATURATED", Unavailable, RETRY, 503, "Retry after pinned pages are released or dirty ones are checkpointed."),
            Self::StaleGeneration { .. } => row("STORE_STALE_GENERATION", Internal, FINAL, 409, "Re-read the current root; the page was reclaimed."),
            Self::PageMissing { .. } => row("STORE_PAGE_MISSING", Internal, FINAL, 404, "Re-read the current root; the page was never written or was reclaimed."),
            Self::TooLarge { .. } => row("STORE_TOO_LARGE", Validation, FINAL, 413, "Split the value or store it as a blob."),
            Self::ForeignCommit => row("STORE_FOREIGN_COMMIT", Internal, FINAL, 409, "Re-read the recovered state and prepare the commit again."),
            Self::CheckpointAhead { .. } => row("STORE_CHECKPOINT_AHEAD", Internal, FINAL, 422, "Checkpoint only records the log has already committed."),
            Self::CheckpointBehind { .. } => row("STORE_CHECKPOINT_BEHIND", Internal, FINAL, 409, "Request a checkpoint past the one already published."),
            Self::BlobMissing { .. } => row("STORE_BLOB_MISSING", NotFound, FINAL, 404, "Store the blob before referring to it."),
            Self::ChunkCorrupt { .. } => row("STORE_CHUNK_CORRUPT", Internal, FINAL, 500, "Restore the blob from its source."),
            Self::LeaseMissing { .. } => row("STORE_LEASE_MISSING", NotFound, FINAL, 404, "Start a new staged upload."),
            Self::SeekBeforeStart => row("STORE_SEEK_BEFORE_START", Validation, FINAL, 416, "Seek to a position at or after the start of the blob."),
            Self::PinRefused { .. } => row("STORE_PIN_REFUSED", Unavailable, FINAL, 409, "Re-read the root pins and request a transition they allow."),
            Self::Poisoned => row("STORE_POISONED", Internal, FINAL, 503, "Reopen the store to recover from the failed write."),
            Self::FullSyncUnavailable { .. } => row("STORE_FULL_SYNC_UNAVAILABLE", Unavailable, FINAL, 500, "Use media whose sync reaches power-loss durability."),
            Self::Exhausted => row("STORE_EXHAUSTED", Unavailable, FINAL, 503, "Reopen the store to start a new recovery epoch."),
        }
    }
}

impl From<worth_id::Error> for Error {
    fn from(_: worth_id::Error) -> Self {
        Self::Exhausted
    }
}

impl From<Error> for io::Error {
    fn from(error: Error) -> Self {
        let kind = match &error {
            Error::Media { kind, .. } => *kind,
            Error::NotFound { .. } | Error::BlobMissing { .. } => io::ErrorKind::NotFound,
            Error::SeekBeforeStart => io::ErrorKind::InvalidInput,
            Error::InvalidName { .. }
            | Error::WriterLocked
            | Error::Crashed
            | Error::Corrupt { .. }
            | Error::ForeignHome { .. }
            | Error::SeedOverHistory
            | Error::InvalidConfig { .. }
            | Error::BudgetExceeded { .. }
            | Error::CacheSaturated { .. }
            | Error::StaleGeneration { .. }
            | Error::PageMissing { .. }
            | Error::TooLarge { .. }
            | Error::ForeignCommit
            | Error::CheckpointAhead { .. }
            | Error::CheckpointBehind { .. }
            | Error::ChunkCorrupt { .. }
            | Error::LeaseMissing { .. }
            | Error::PinRefused { .. }
            | Error::Poisoned
            | Error::FullSyncUnavailable { .. }
            | Error::Exhausted => io::ErrorKind::Other,
        };
        io::Error::new(kind, error)
    }
}
