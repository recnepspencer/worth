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
    NotFound {
        name: String,
    },
    /// A name would leave the media root or is not a plain relative path.
    InvalidName {
        name: String,
        reason: &'static str,
    },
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
    ForeignHome {
        expected: HomeId,
        found: HomeId,
    },
    /// A create-only open found an occupied directory.
    DirectoryOccupied,
    ArchiveBehind,
    ArchivePressure,
    ArchiveDiverged,
    ArchiveState,
    ReplicaRole,
    ArchiveLimit {
        required: u64,
    },
    OutsideCoverage,
    BackupIndeterminate {
        id: crate::BackupId,
    },
    /// A seeded open found media that already holds a store.
    SeedOverHistory,
    /// A configuration value is outside its legal range.
    InvalidConfig {
        reason: &'static str,
    },
    /// A request would overrun one budget of the storage envelope.
    BudgetExceeded {
        resource: BudgetResource,
        requested: u64,
        limit: u64,
    },
    /// Every frame of a cache shard is pinned; the probe gave up.
    CacheSaturated {
        shard: usize,
        probes: usize,
    },
    /// A page reference names a slot that has since been reused.
    StaleGeneration {
        slot: u64,
        presented: u64,
        current: u64,
    },
    /// A page reference names a slot that holds no live page.
    PageMissing {
        slot: u64,
        generation: u64,
    },
    /// A record or page is larger than its frame can carry.
    TooLarge {
        bytes: u64,
        limit: u64,
    },
    /// A pending commit was issued by another store or recovery epoch.
    ForeignCommit,
    /// A peer cannot attest this proposed authority ceiling.
    ClockAhead,
    /// Local media cannot meet the independent member continuity floor.
    VoterRollback,
    /// A checkpoint names records the WAL has not assigned yet.
    CheckpointAhead {
        through: u64,
        last: u64,
    },
    /// A checkpoint was requested below the one already published.
    CheckpointBehind {
        through: u64,
        checkpointed: u64,
    },
    /// A blob is not stored.
    BlobMissing {
        blob: String,
    },
    /// A chunk's bytes no longer hash to its name.
    ChunkCorrupt {
        chunk: String,
    },
    /// A staging lease is unknown or already closed.
    LeaseMissing {
        lease: u64,
    },
    /// Another writer still owns this upload.
    LeaseBusy,
    /// A seek before the start of a blob.
    SeekBeforeStart,
    /// A root pin transition refused.
    PinRefused {
        reason: &'static str,
    },
    /// A durable write failed earlier; the store refuses further writes until reopened.
    Poisoned,
    /// A full sync returned without power-loss durability, so nothing it
    /// covered may be reported durable.
    FullSyncUnavailable {
        name: String,
    },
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
            Self::ArchiveBehind => f.write_str("archive must catch up before checkpoint or drain"),
            Self::ArchivePressure => f.write_str("archive hold capacity reached before append"),
            Self::ArchiveDiverged => f.write_str("archive successor differs from retained history"),
            Self::ReplicaRole => f.write_str("replica role or enrollment mismatch"),
            Self::ArchiveState => f.write_str("archive enrollment or state mismatch"),
            Self::ArchiveLimit { required } => write!(f, "archive retry needs {required} frames"),
            Self::OutsideCoverage => f.write_str("point outside verified coverage"),
            Self::BackupIndeterminate { .. } => f.write_str("backup completion durability unknown"),
            Self::DirectoryOccupied => f.write_str(
                "the directory is occupied; create a home in an empty directory",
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
            Self::VoterRollback => f.write_str("voter media does not match independent custody"),
            Self::ClockAhead => f.write_str("voter clock reservation exceeds the permitted offset"),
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
                "chunk {chunk} no longer matches its content hash. Restore the blob from its source"
            ),
            Self::LeaseMissing { lease } => write!(
                f,
                "staging lease {lease} is unknown or closed; start a new writer"
            ),
            Self::LeaseBusy => f.write_str("the upload still has an attached writer"),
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

impl Error {
    /// The stable facts of this refusal: its code, whether a retry can
    /// succeed, its S8 posture, its HTTP status and a fix hint.
    #[rustfmt::skip]
    pub const fn spec(&self) -> ErrorSpec {
        use RefusalKind::{Conflict, Internal, NotFound, Unavailable, Validation};
        match self {
            Self::Media { .. } => ErrorSpec::new("STORE_MEDIA", Internal, FINAL, true, 500, "Check the device and its permissions, then reopen the store."),
            Self::NotFound { .. } => ErrorSpec::new("STORE_NOT_FOUND", NotFound, FINAL, true, 404, "Name an artifact that exists on the media."),
            Self::InvalidName { .. } => ErrorSpec::new("STORE_INVALID_NAME", Validation, FINAL, true, 422, "Use a relative path of lowercase segments."),
            Self::WriterLocked => ErrorSpec::new("STORE_WRITER_LOCKED", Conflict, RETRY, true, 423, "Retry once the other writer has closed the store."),
            Self::Crashed => ErrorSpec::new("STORE_CRASHED", Internal, FINAL, true, 503, "Reopen the store to run recovery."),
            Self::Corrupt { .. } => ErrorSpec::new("STORE_CORRUPT", Internal, FINAL, true, 500, "Restore the artifact from a replica or run scrub."),
            Self::ForeignHome { .. } => ErrorSpec::new("STORE_FOREIGN_HOME", Validation, FINAL, true, 409, "Open the media that belongs to this home."),
            Self::DirectoryOccupied => ErrorSpec::new("STORE_DIRECTORY_OCCUPIED", Conflict, FINAL, true, 409, "Create a home in an empty directory."),
            Self::ArchiveBehind => ErrorSpec::new("STORE_ARCHIVE_BEHIND", Conflict, FINAL, true, 409, "Archive through the checkpoint first."),
            Self::ArchivePressure => ErrorSpec::new("STORE_ARCHIVE_PRESSURE", Unavailable, FINAL, true, 503, "Drain and checkpoint before retrying."),
            Self::ArchiveDiverged => ErrorSpec::new("STORE_ARCHIVE_DIVERGED", Conflict, FINAL, true, 409, "Check archive custody and contents."),
            Self::ReplicaRole => ErrorSpec::new("STORE_REPLICA_ROLE", Conflict, FINAL, true, 409, "Check the enrolled replica role."),
            Self::ArchiveState => ErrorSpec::new("STORE_ARCHIVE_STATE", Conflict, FINAL, true, 409, "Check archive enrollment."),
            Self::ArchiveLimit { .. } => ErrorSpec::new("STORE_ARCHIVE_LIMIT", Conflict, FINAL, true, 409, "Retry with the required frame count."),
            Self::OutsideCoverage => ErrorSpec::new("STORE_OUTSIDE_COVERAGE", Conflict, FINAL, true, 409, "Choose a verified point."),
            Self::BackupIndeterminate { .. } => ErrorSpec::new("STORE_BACKUP_INDETERMINATE", Conflict, FINAL, true, 409, "Confirm completion with the original backup ID."),
            Self::SeedOverHistory => ErrorSpec::new("STORE_SEED_OVER_HISTORY", Validation, FINAL, true, 409, "Seed a store only onto empty media."),
            Self::InvalidConfig { .. } => ErrorSpec::new("STORE_INVALID_CONFIG", Validation, FINAL, true, 422, "Correct the configuration value the message names."),
            Self::BudgetExceeded { .. } => ErrorSpec::new("STORE_BUDGET_EXCEEDED", Unavailable, RETRY, true, 503, "Retry after pins are released or a checkpoint runs, or raise the budget."),
            Self::CacheSaturated { .. } => ErrorSpec::new("STORE_CACHE_SATURATED", Unavailable, RETRY, true, 503, "Retry after pinned pages are released or dirty ones are checkpointed."),
            Self::StaleGeneration { .. } => ErrorSpec::new("STORE_STALE_GENERATION", Internal, FINAL, true, 409, "Re-read the current root; the page was reclaimed."),
            Self::PageMissing { .. } => ErrorSpec::new("STORE_PAGE_MISSING", Internal, FINAL, true, 404, "Re-read the current root; the page was never written or was reclaimed."),
            Self::TooLarge { .. } => ErrorSpec::new("STORE_TOO_LARGE", Validation, FINAL, true, 413, "Split the value or store it as a blob."),
            Self::VoterRollback => ErrorSpec::new("STORE_VOTER_ROLLBACK", Conflict, FINAL, true, 409, "Recover the current voter media and its original independent witness."),
            Self::ClockAhead => ErrorSpec::new("STORE_CLOCK_AHEAD", Conflict, FINAL, true, 503, "Check member wall clocks before retrying the reservation."),
            Self::ForeignCommit => ErrorSpec::new("STORE_FOREIGN_COMMIT", Internal, FINAL, true, 409, "Re-read the recovered state and prepare the commit again."),
            Self::CheckpointAhead { .. } => ErrorSpec::new("STORE_CHECKPOINT_AHEAD", Internal, FINAL, true, 422, "Checkpoint only records the log has already committed."),
            Self::CheckpointBehind { .. } => ErrorSpec::new("STORE_CHECKPOINT_BEHIND", Internal, FINAL, true, 409, "Request a checkpoint past the one already published."),
            Self::BlobMissing { .. } => ErrorSpec::new("STORE_BLOB_MISSING", NotFound, FINAL, true, 404, "Store the blob before referring to it."),
            Self::ChunkCorrupt { .. } => ErrorSpec::new("STORE_CHUNK_CORRUPT", Internal, FINAL, true, 500, "Restore the blob from its source."),
            Self::LeaseMissing { .. } => ErrorSpec::new("STORE_LEASE_MISSING", NotFound, FINAL, true, 404, "Start a new staged upload."),
            Self::LeaseBusy => ErrorSpec::new("STORE_LEASE_BUSY", Unavailable, RETRY, true, 503, "Retry when the previous writer has detached."),
            Self::SeekBeforeStart => ErrorSpec::new("STORE_SEEK_BEFORE_START", Validation, FINAL, true, 416, "Seek to a position at or after the start of the blob."),
            Self::PinRefused { .. } => ErrorSpec::new("STORE_PIN_REFUSED", Unavailable, FINAL, true, 409, "Re-read the root pins and request a transition they allow."),
            Self::Poisoned => ErrorSpec::new("STORE_POISONED", Internal, FINAL, true, 503, "Reopen the store to recover from the failed write."),
            Self::FullSyncUnavailable { .. } => ErrorSpec::new("STORE_FULL_SYNC_UNAVAILABLE", Unavailable, FINAL, true, 500, "Use media whose sync reaches power-loss durability."),
            Self::Exhausted => ErrorSpec::new("STORE_EXHAUSTED", Unavailable, FINAL, true, 503, "Reopen the store to start a new recovery epoch."),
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
            Error::DirectoryOccupied => io::ErrorKind::AlreadyExists,
            Error::SeekBeforeStart => io::ErrorKind::InvalidInput,
            Error::InvalidName { .. }
            | Error::ArchiveBehind
            | Error::ArchivePressure
            | Error::ArchiveDiverged
            | Error::ReplicaRole
            | Error::ArchiveState
            | Error::ArchiveLimit { .. }
            | Error::OutsideCoverage
            | Error::BackupIndeterminate { .. }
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
            | Error::VoterRollback
            | Error::ClockAhead
            | Error::ForeignCommit
            | Error::CheckpointAhead { .. }
            | Error::CheckpointBehind { .. }
            | Error::ChunkCorrupt { .. }
            | Error::LeaseMissing { .. }
            | Error::LeaseBusy
            | Error::PinRefused { .. }
            | Error::Poisoned
            | Error::FullSyncUnavailable { .. }
            | Error::Exhausted => io::ErrorKind::Other,
        };
        io::Error::new(kind, error)
    }
}
