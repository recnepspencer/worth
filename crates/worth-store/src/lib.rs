//! Physical storage for one WORTH home.
//!
//! A [`Store`] owns one [`Media`]: a framed, checksummed write-ahead log
//! with leader/follower group commit and four [`Durability`] tiers, a
//! recovery that reserves a fresh recovery epoch before it cuts a torn
//! tail, one unified [`Store::checkpoint`], paged tree nodes behind a
//! sharded CLOCK frame cache bounded by a [`StorageBudgetEnvelope`], and a
//! content-addressed, deduplicating [`BlobStore`].
//!
//! Only this crate can mint [`DurablyCommitted`]: holding one proves the
//! record's WAL sync and manifest publication completed.
//!
//! ```
//! use worth_id::HomeId;
//! use worth_store::{Durability, RamDisk, RamMedia, Store, StoreConfig};
//!
//! let disk = RamDisk::new();
//! let config = StoreConfig::new(HomeId::from_bytes([7; 16]));
//! let (store, recovery) = Store::open(RamMedia::new(&disk), config.clone())?;
//! assert!(recovery.records().is_empty());
//!
//! let durable = store.commit(b"hello", Durability::StrictFullSync, ())?.durable().expect("fully synced");
//! let _draft = store.commit(b"draft", Durability::MemoryOnly, ())?;
//! disk.crash();
//! drop(store);
//!
//! let (reopened, recovery) = Store::open(RamMedia::new(&disk), config)?;
//! assert_eq!(recovery.records().len(), 1);
//! assert_eq!(recovery.records()[0].payload(), b"hello");
//! assert_eq!(recovery.records()[0].stamp(), durable.stamp());
//! assert!(reopened.epoch() > durable.stamp().epoch());
//! # Ok::<(), worth_store::Error>(())
//! ```

#![forbid(unsafe_code)]

mod archive;
mod backup_id;
mod birth_key;
pub use birth_key::BirthKey;
mod blob;
mod cache;
mod checkpoint;
mod cluster;
mod config;
mod crc32c;
mod durability;
mod enrollment;
mod error;
mod kernel;
mod little_endian;
mod manifest;
mod media;
mod page_ref;
mod pages;
mod recovery;
mod recovery_limits;
pub use recovery_limits::RecoveryLimits;
mod replica;
pub use enrollment::replica::{ReplicaBinding, ReplicaPoint};
pub use replica::{
    BlobNeedResume, ExportCursor, HeldParts, ReplicaPageWriter, ReplicaResume, ReplicaStore,
    ReplicaTransfer, ReseedReason,
};
mod store;
mod wal;

pub use archive::{
    AnchorRequest, ArchivePlan, AuditInterval, AuditPackage, AuditSigner, BackupArchive, BackupCut,
    BackupParts, BackupReceipt, BackupRequest, RecoveryPoint, SignedAnchor, VerifiedBase,
    VerifiedChain, VerifiedCheckpoint,
};
pub use backup_id::BackupId;
pub use blob::{
    BlobId, BlobInventory, BlobPin, BlobReadView, BlobReader, BlobStore, BlobSweep,
    BlobTransferNeed, BlobTransferOffer, BlobWriter, LeaseId, ReclaimLimits, ReclaimReport,
    ScrubReport, CHUNK_BYTES as BLOB_CHUNK_BYTES,
};
pub use cache::{
    CacheStats, DecodedCache, SharedCachePool, StorageBudgetEnvelope, StorageRequest, StorageUsage,
};
pub use checkpoint::{ArchiveStart, CheckpointReceipt};
pub use cluster::{
    AppendReply, AppendRequest, ClusterLeaderToken, ClusterSnapshot, ClusterStatus, ClusterStore,
    PreVote, PreVoteRequest, QuorumCommitted, ReadIndex, RequestVote, Vote,
};
pub use config::{
    ReplicaConfig, StorageCache, StoragePolicy, StoreConfig, DEFAULT_MAX_COMMIT_BYTES,
    DEFAULT_REPLICA_CHECKPOINT_EVERY_RECORDS, MAX_PROTOCOL_COMMIT_BYTES, REPLICA_PART_BYTES,
};
pub use crc32c::crc32c;
pub use durability::{
    AppendFailure, Commit, Durability, DurablyCommitted, Lsn, PendingCommit, TailFence,
};
pub use enrollment::{ArchiveEnd, ArchiveId, ArchiveState, ArchiveStatus, RangeReceipt};
pub use error::{BudgetResource, Error, MediaOp};
pub use manifest::{
    ClusterConfig, ClusterGenesis, ClusterId, LogCoord, MemberKey, StoreRole, MANIFEST_NAME,
};
pub use media::{
    AchievedDurability, DirectoryMode, FaultEffect, FaultPlan, FsMedia, Media,
    MediaCounterObserver, MediaCounterSnapshot, RamDisk, RamMedia, ReaderExclusion, SyncStrength,
    WriterLease,
};
pub use page_ref::PageRef;
pub use pages::{PagedNodeStore, PinnedFrame, RootPin, MAX_PAGE_BYTES, MAX_PAGE_CHILDREN};
pub use recovery::{RecoveredRecord, Recovery, RecoveryReader, RecoveryReport};
pub use store::{
    ArchiveControl, CoveredRange, DurableRange, SnapshotDirectory, Store, StoreSource,
};
pub use wal::{AdmissionClass, BatchingPolicy, WAL_DIR};
pub type BlobCharges = std::collections::BTreeMap<BlobId, u64>;
pub(crate) type PinnedBlobs = std::collections::BTreeMap<BlobId, (u64, BlobPin)>;
