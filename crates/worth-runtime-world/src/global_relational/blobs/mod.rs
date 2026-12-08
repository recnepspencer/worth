//! Home-wide custody and space accounting for uncommitted blob extents.

use std::collections::BTreeMap;
use std::sync::{atomic::AtomicU64, Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_foundational::time::MonotonicInstant;

mod attempt;
pub use attempt::{AttemptBlobMedia, AttemptBlobStaging, AttemptStagingGuard};
mod upload;
pub use upload::BlobStageUpload;
mod reachability;
pub(crate) use reachability::BlobHeadMoveHold;
pub use reachability::{BlobCollection, BlobSnapshotHold};
mod expiry;
pub use expiry::BlobStagingDeletion;
mod promotion;
pub use promotion::BlobPromotion;
mod readmission;
pub use readmission::reachability_entry;
mod reference;
pub use reference::BlobRef;
mod resumable;
pub use resumable::ResumableStageClaim;
#[cfg(test)]
mod tests;

const LEASE_DURATION: Duration = Duration::from_secs(15 * 60);
const MAX_STAGINGS: usize = 1024;

impl super::GlobalRelationalWorld {
    #[doc(hidden)]
    pub fn blob_staging(&self) -> &BlobStaging {
        &self.blob_staging
    }
}

/// A staging identifier may be retained for a keyed action retry. It
/// carries neither a staging lease nor authority to read blob bytes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct StagedBlobId([u8; 32]);

impl StagedBlobId {
    /// Decode an untrusted staging coordinate. Attaching still requires
    /// current, principal-bound staging custody in the target Home.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    #[doc(hidden)]
    pub const fn object_bytes(self) -> [u8; 32] {
        self.0
    }
}

/// A finished upload still in staging custody.
#[derive(Debug)]
#[must_use = "the staging remains available until attached or expired"]
pub struct StagedBlob {
    id: StagedBlobId,
    digest: [u8; 32],
    byte_len: u64,
}

impl StagedBlob {
    pub const fn id(&self) -> StagedBlobId {
        self.id
    }

    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }

    pub const fn byte_len(&self) -> u64 {
        self.byte_len
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlobStageDenial {
    QuotaExceeded,
    Unavailable,
}

/// The owner of the staging lease table for one Global Relational World.
pub struct BlobStaging {
    home: HomeIdentity,
    state: Mutex<State>,
    collection_released: Condvar,
    reader_opens: Arc<AtomicU64>,
}

#[derive(Default)]
struct State {
    resumable: resumable::ResumableReservations,
    next: u64,
    attempt_stage_io: u64,
    reaped_attempt_leases: usize,
    used_bytes: u64,
    leases: BTreeMap<StagedBlobId, Lease>,
    sweep_cursor: Option<StagedBlobId>,
    committed: BTreeMap<[u8; 32], reference::CommittedBlob>,
    committed_cursor: Option<[u8; 32]>,
    receipts: BTreeMap<u64, Vec<reference::BlobRecord>>,
    active_head_moves: usize,
    snapshot_holds: usize,
    collecting: bool,
    unresolved: bool,
}

struct Lease {
    attempt_owned: bool,
    object: [u8; 32],
    principal: [u8; 32],
    expires: MonotonicInstant,
    bytes: u64,
    phase: LeasePhase,
}

#[derive(Clone, Copy)]
enum LeasePhase {
    Uploading,
    Ready([u8; 32]),
    Publishing([u8; 32]),
    Sweeping([u8; 32]),
}

impl BlobStaging {
    pub(super) fn new(home: HomeIdentity) -> Self {
        Self {
            home,
            state: Mutex::default(),
            collection_released: Condvar::new(),
            reader_opens: Arc::default(),
        }
    }

    /// Holds one staging slot. Bytes are reserved against the same ceiling
    /// immediately before they are passed to the backing upload.
    #[doc(hidden)]
    pub fn reserve(
        &self,
        incarnation: HomeIncarnation,
        principal: [u8; 32],
        now: MonotonicInstant,
        quota: u64,
    ) -> Result<BlobStageUpload<'_>, BlobStageDenial> {
        self.reserve_with_credit(incarnation, principal, now, quota, 0)
    }

    fn reserve_with_credit(
        &self,
        incarnation: HomeIncarnation,
        principal: [u8; 32],
        now: MonotonicInstant,
        quota: u64,
        credit: u64,
    ) -> Result<BlobStageUpload<'_>, BlobStageDenial> {
        let expires = now
            .checked_add(LEASE_DURATION)
            .ok_or(BlobStageDenial::Unavailable)?;
        let mut state = self.lock()?;
        let resumed = usize::from(credit != 0);
        if state
            .used_bytes
            .saturating_add(state.resumable.bytes.saturating_sub(credit))
            >= quota
            || state.leases.len() + state.resumable.uploads.len() - resumed >= MAX_STAGINGS
        {
            return Err(BlobStageDenial::QuotaExceeded);
        }
        let sequence = state
            .next
            .checked_add(1)
            .ok_or(BlobStageDenial::Unavailable)?;
        let mut object = [0; 32];
        object[..16].copy_from_slice(&self.home.bytes());
        object[16..24].copy_from_slice(&incarnation.get().to_le_bytes());
        object[24..].copy_from_slice(&sequence.to_le_bytes());
        let id = StagedBlobId(object);
        state.next = sequence;
        state.leases.insert(
            id,
            Lease {
                attempt_owned: false,
                object,
                principal,
                expires,
                bytes: 0,
                phase: LeasePhase::Uploading,
            },
        );
        Ok(BlobStageUpload::new(self, id, quota, credit))
    }

    /// Observes a sealed staging under its original principal and timeline.
    /// The journal settlement must still admit it against current custody.
    #[doc(hidden)]
    pub fn observe_attachment(
        &self,
        id: StagedBlobId,
        principal: [u8; 32],
        now: MonotonicInstant,
    ) -> Result<BlobAttachment, BlobStageDenial> {
        let state = self.lock()?;
        let lease = state
            .leases
            .get(&id)
            .filter(|lease| lease.is_available(principal, now))
            .ok_or(BlobStageDenial::Unavailable)?;
        let LeasePhase::Ready(digest) = lease.phase else {
            return Err(BlobStageDenial::Unavailable);
        };
        Ok(BlobAttachment {
            id,
            object: lease.object,
            digest,
            byte_len: lease.bytes,
            principal,
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, BlobStageDenial> {
        let state = self
            .state
            .lock()
            .map_err(|_| BlobStageDenial::Unavailable)?;
        if state.unresolved {
            return Err(BlobStageDenial::Unavailable);
        }
        Ok(state)
    }
}

impl State {
    fn retire(&mut self, id: StagedBlobId) {
        if let Some(lease) = self.leases.remove(&id) {
            self.used_bytes -= lease.bytes;
        }
    }
}

impl Lease {
    fn is_available(&self, principal: [u8; 32], now: MonotonicInstant) -> bool {
        self.principal == principal
            && now.cmp_same_epoch(self.expires) == Ok(std::cmp::Ordering::Less)
    }
}

/// A staging observed for one candidate. Only a published commit issues a
/// committed reference.
#[derive(Debug)]
pub struct BlobAttachment {
    id: StagedBlobId,
    object: [u8; 32],
    digest: [u8; 32],
    byte_len: u64,
    principal: [u8; 32],
}

impl BlobAttachment {
    #[doc(hidden)]
    pub const fn parts(&self) -> ([u8; 32], [u8; 32], u64) {
        (self.object, self.digest, self.byte_len)
    }
}
