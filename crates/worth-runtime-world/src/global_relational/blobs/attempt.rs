//! Staging leases owned by an unpublished mutation or producer attempt.
use super::super::GlobalRelationalWorld;
use super::{BlobAttachment, BlobStageDenial, LeasePhase, StagedBlobId};
use std::sync::Arc;
use worth_foundational::{facade::HomeIncarnation, time::MonotonicInstant};

/// The Home's physical implementation of immutable payload storage and lease markers.
pub trait AttemptBlobMedia: Send + Sync {
    fn stage(
        &self,
        id: StagedBlobId,
        object: [u8; 32],
        bytes: &[u8],
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), BlobStageDenial>;

    fn retire_lease(&self, id: StagedBlobId);
}

pub struct AttemptBlobStaging {
    world: Arc<GlobalRelationalWorld>,
    media: Arc<dyn AttemptBlobMedia>,
    incarnation: HomeIncarnation,
    principal: [u8; 32],
    quota: u64,
    now: MonotonicInstant,
    producer: bool,
}

impl super::BlobStaging {
    #[doc(hidden)]
    pub fn note_reaped_attempt_leases(&self, count: usize) {
        if let Ok(mut state) = self.lock() {
            state.reaped_attempt_leases = count;
        }
    }

    /// Active reservations, attempted staging I/O, and startup lease cleanup.
    #[doc(hidden)]
    pub fn attempt_lease_activity(&self) -> Option<(usize, u64, usize)> {
        let state = self.lock().ok()?;
        Some((
            state.leases.len(),
            state.attempt_stage_io,
            state.reaped_attempt_leases,
        ))
    }
}

impl AttemptBlobStaging {
    pub fn new(
        world: Arc<GlobalRelationalWorld>,
        media: Arc<dyn AttemptBlobMedia>,
        incarnation: HomeIncarnation,
        principal: [u8; 32],
        quota: u64,
        now: MonotonicInstant,
        producer: bool,
    ) -> Self {
        Self {
            world,
            media,
            incarnation,
            principal,
            quota,
            now,
            producer,
        }
    }

    pub const fn is_producer(&self) -> bool {
        self.producer
    }

    pub fn stage(
        &self,
        digest: [u8; 32],
        bytes: &[u8],
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<AttemptStagingGuard, BlobStageDenial> {
        let staging = self.world.blob_staging();
        let mut upload = staging.reserve(self.incarnation, self.principal, self.now, self.quota)?;
        let id = upload.id();
        upload.reserve_bytes(bytes.len() as u64)?;
        {
            let mut state = staging.lock()?;
            if state.collecting {
                return Err(BlobStageDenial::Unavailable);
            }
            let lease = state
                .leases
                .get_mut(&id)
                .expect("the upload holds its lease");
            lease.attempt_owned = true;
            lease.object = digest;
            state.attempt_stage_io = state.attempt_stage_io.saturating_add(1);
        }
        let guard = AttemptStagingGuard {
            world: Arc::clone(&self.world),
            media: Arc::clone(&self.media),
            id,
            principal: self.principal,
        };
        self.media.stage(id, digest, bytes, execution)?;
        let _ = upload.finish(digest, bytes.len() as u64, self.now)?;
        Ok(guard)
    }
}

/// Drops the lease marker and quota reservation without touching payload bytes.
pub struct AttemptStagingGuard {
    world: Arc<GlobalRelationalWorld>,
    media: Arc<dyn AttemptBlobMedia>,
    id: StagedBlobId,
    principal: [u8; 32],
}

impl std::fmt::Debug for AttemptStagingGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttemptStagingGuard")
            .field("id", &self.id)
            .finish()
    }
}

impl AttemptStagingGuard {
    pub const fn id(&self) -> StagedBlobId {
        self.id
    }

    pub fn observe(&self, now: MonotonicInstant) -> Result<BlobAttachment, BlobStageDenial> {
        self.world
            .blob_staging()
            .observe_attachment(self.id, self.principal, now)
    }
}

impl Drop for AttemptStagingGuard {
    fn drop(&mut self) {
        self.media.retire_lease(self.id);
        let mut state = self
            .world
            .blob_staging()
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.leases.get(&self.id).is_some_and(|lease| {
            matches!(lease.phase, LeasePhase::Uploading | LeasePhase::Ready(_))
        }) {
            state.retire(self.id);
        }
    }
}
