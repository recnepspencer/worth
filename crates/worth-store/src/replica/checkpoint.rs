//! Replica checkpointing, WAL retirement, scoped non-escapable page writer,
//! and `have/need` direct chunk ingest.
//!
//! A replica advances its continuity base, checkpoint LSN, page index and
//! `wal_first_segment` atomically in one manifest replace, retiring WAL
//! segments strictly at or below the durable point (never ahead of the new
//! continuity base).

use std::io::Read;
use std::sync::{Arc, Mutex};

use super::ReplicaStore;
use crate::enrollment::replica::{ReplicaEnrollment, Role};
use crate::manifest::{Manifest, MANIFEST_NAME};
use crate::{
    BlobPin, BlobTransferNeed, BlobTransferOffer, CheckpointReceipt, Error, Lsn, Media, PageRef,
    PagedNodeStore, ReplicaPoint,
};

/// Scoped, non-cloneable page writer passed to [`ReplicaStore::checkpoint_state`].
///
/// Revoked unconditionally the instant `checkpoint_state` returns (whether `Ok`,
/// `Err`, or unwind), so a replica can never leak writable page or blob handles.
pub struct ReplicaPageWriter {
    inner: Arc<Mutex<Option<PagedNodeStore>>>,
}

impl ReplicaPageWriter {
    fn scoped(pages: &PagedNodeStore) -> (Self, RevokeOnDrop) {
        let inner = Arc::new(Mutex::new(Some(pages.clone())));
        let guard = RevokeOnDrop(Arc::clone(&inner));
        (Self { inner }, guard)
    }

    /// Writes an immutable checkpoint page into the replica's page store while
    /// this scoped capability is active; refuses with [`Error::ReplicaRole`]
    /// once `checkpoint_state` has returned.
    pub fn write(&self, bytes: &[u8], children: &[PageRef]) -> Result<PageRef, Error> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let pages = guard.as_ref().ok_or(Error::ReplicaRole)?;
        pages.write(bytes, children)
    }
}

struct RevokeOnDrop(Arc<Mutex<Option<PagedNodeStore>>>);

impl Drop for RevokeOnDrop {
    fn drop(&mut self) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

impl ReplicaStore {
    /// Current checkpointed continuity base of an installed replica.
    pub fn base(&self) -> Option<ReplicaPoint> {
        (self.state.role != Role::InstallingReplica).then_some(self.state.base)
    }

    /// Original installation seed point (immutable after install).
    pub fn installed(&self) -> Option<ReplicaPoint> {
        (self.state.role != Role::InstallingReplica).then_some(self.state.installed)
    }

    /// Current checkpoint generation recorded in the replica's manifest.
    pub fn checkpoint_generation(&self) -> u64 {
        self.manifest.checkpoint_generation
    }

    /// Configured automatic checkpoint cadence in imported records (`0` = off).
    pub fn checkpoint_interval(&self) -> usize {
        self.replica_config.checkpoint_interval()
    }

    /// Imported records currently ahead of the replica's continuity base.
    pub fn records_since_checkpoint(&self) -> usize {
        self.records_since_checkpoint
    }

    /// Whether the replica has accumulated enough imported records since its
    /// last checkpoint to trigger periodic WAL-retiring checkpointing.
    pub fn should_checkpoint(&self) -> bool {
        let interval = self.replica_config.checkpoint_interval();
        interval > 0
            && self.state.role == Role::Replica
            && self.records_since_checkpoint >= interval
    }

    fn authorized_offer(
        &self,
        offer: &BlobTransferOffer,
    ) -> Result<&super::resume::BlobNeedResume, Error> {
        if self.state.role != Role::Replica {
            return Err(Error::ReplicaRole);
        }
        let Some(authorized) = self.staging.as_ref().and_then(|s| s.need.as_ref()) else {
            return Err(Error::ReplicaRole);
        };
        if offer.offer_digest()? != authorized.offer_digest {
            return Err(Error::ReplicaRole);
        }
        Ok(authorized)
    }

    /// Computes missing chunks against this active replica's [`BlobStore`] for
    /// an **authorized** successor offer (0 bytes needed for already-present
    /// chunks). Refuses installing, retired, or quarantined replicas and any
    /// unadmitted inventory.
    pub fn plan_blob_receive(&self, offer: &BlobTransferOffer) -> Result<BlobTransferNeed, Error> {
        let _ = self.authorized_offer(offer)?;
        self.blobs.plan_receive(offer)
    }

    /// Directly streams chunks requested for an **authorized** successor offer
    /// into a leased upload on this active replica's [`BlobStore`].
    ///
    /// Refuses installing, retired, or quarantined replicas, and refuses any
    /// offer/need that does not match the currently admitted successor offer
    /// staged via authenticated [`ReplicaStore::receive`].
    pub fn ingest_blob_stream(
        &self,
        offer: &BlobTransferOffer,
        need: &BlobTransferNeed,
        input: &mut dyn Read,
    ) -> Result<Vec<BlobPin>, Error> {
        let authorized = self.authorized_offer(offer)?;
        if offer.decode_need_bitset(&authorized.bits)? != *need {
            return Err(Error::ReplicaRole);
        }
        self.blobs.ingest_stream(offer, need, input)
    }

    /// Runs the ordinary CoW page-index checkpoint and WAL-retirement path on
    /// this replica, advancing its continuity base, `checkpoint_lsn`,
    /// `wal_first_segment`, and `page_index` atomically in **one** manifest
    /// replacement.
    ///
    /// Page write authority is granted exclusively through a non-cloneable
    /// [`ReplicaPageWriter`] revoked unconditionally when `flush` returns.
    pub fn checkpoint_state<E: From<Error>>(
        &mut self,
        flush: impl FnOnce(ReplicaPageWriter) -> Result<Vec<PageRef>, E>,
    ) -> Result<CheckpointReceipt, E> {
        if self.state.role != Role::Replica {
            return Err(Error::ReplicaRole.into());
        }
        let roots = {
            let (writer, _revoke) = ReplicaPageWriter::scoped(&self.pages);
            flush(writer)?
        };
        Ok(self.publish_checkpoint(roots)?)
    }

    fn publish_checkpoint(&mut self, roots: Vec<PageRef>) -> Result<CheckpointReceipt, Error> {
        let point = self.state.durable;
        let generation = self
            .manifest
            .checkpoint_generation
            .max(self.manifest.page_index)
            .checked_add(1)
            .ok_or(Error::Exhausted)?;
        self.blobs.persist_index()?;
        let wal = self.wal.as_ref().ok_or(Error::ReplicaRole)?;
        let sealed = wal.seal()?;
        let pages = self.pages.checkpoint(&roots, generation)?;
        let retired_pages = pages.retired;
        let (retired, wal_first_segment) = wal.retirement(point.lsn);
        let previous_index = self.manifest.page_index;
        let next_state = ReplicaEnrollment {
            base: point,
            durable: point,
            ..self.state
        };
        let next = Manifest {
            replica: Some(next_state),
            epoch: self.manifest.epoch.max(point.epoch),
            durable_through: self.manifest.durable_through.max(sealed).max(point.lsn),
            checkpoint_lsn: point.lsn,
            recovery_cut: point.lsn,
            checkpoint_generation: generation,
            wal_first_segment,
            page_index: generation,
            roots,
            voter: None,
            ..self.manifest.clone()
        };
        if let Err(error) = self.media.atomic_replace(MANIFEST_NAME, &next.encode()?) {
            self.pages.abandoned();
            return Err(error);
        }
        self.manifest = next;
        self.state = next_state;
        // Preserve `self.staging` across checkpoint publication: `durable` did
        // not advance, so any staged multipart/have-need successor remains valid.
        self.records_since_checkpoint = 0;
        wal.forget(&retired);
        self.blobs.checkpointed();
        let mut deleted = self.pages.published(previous_index, pages);
        for segment in &retired {
            deleted = deleted.and(self.media.remove(&segment.name()));
        }
        deleted?;
        Ok(CheckpointReceipt {
            lsn: Lsn::new(point.lsn),
            generation,
            retired_segments: retired.len(),
            retired_pages,
        })
    }
}
