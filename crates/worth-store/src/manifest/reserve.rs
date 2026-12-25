//! Deferred epoch reservation.
//!
//! Recovery that finds a clean image (a durable WAL prefix ending exactly
//! where the published manifest says it does, no torn tail, no stale file
//! and no repair beyond a sync) admits it without writing anything. The
//! epoch it proposes stays private until the first write that could carry
//! it: a WAL append, a staging lease, a blob collection pass, a checkpoint
//! or an archive publication. That write first applies the deferred blob
//! syncs, then publishes the epoch and recovery cut with one
//! `atomic_replace`. It owes a WAL holding frames no sync: a segment's
//! header and name are durable before its first frame, and the manifest
//! covers only frames the WAL had synced. An empty tip no checkpoint sealed
//! may have lost its name, so the reservation syncs it and the WAL directory
//! first, as eager recovery does.
//! Until then no `(epoch, LSN)` stamp, lease number or cut exists that
//! names the proposed epoch, so a crash before reservation leaves an image
//! the next recovery admits the same way.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use super::{Manifest, OpenManifest, MANIFEST_NAME};
use crate::blob::recover::BlobRepair;
use crate::blob::EpochGate;
use crate::media::{sync_full, Health};
use crate::wal::{Segment, WAL_DIR};
use crate::{Error, Media};

/// What an admitted clean recovery still owes the media before its epoch
/// may be issued.
pub(crate) struct Deferred {
    pub(crate) epoch: u32,
    pub(crate) last: u64,
    /// The empty tip whose header and name are not yet certain.
    pub(crate) unsealed: Option<Segment>,
    pub(crate) repairs: Vec<BlobRepair>,
}

impl OpenManifest {
    /// What the blob store's writes run first while the epoch is deferred.
    pub(crate) fn gate(self: &Arc<Self>) -> Option<EpochGate> {
        let manifest = Arc::clone(self);
        let gate: EpochGate = Arc::new(move |media: &dyn Media| manifest.reserve(media));
        (!self.reserved()).then_some(gate)
    }

    /// Whether the epoch this open issues is published.
    pub(crate) fn reserved(&self) -> bool {
        self.reserved.load(Ordering::Acquire)
    }

    /// Publish the deferred epoch once; later calls return immediately.
    /// A failure fuses the store: the manifest may already name the epoch.
    /// So does a media panic, which drops the taken reservation: no later
    /// write may find it gone and issue the epoch unpublished.
    pub(crate) fn reserve(&self, media: &dyn Media) -> Result<(), Error> {
        if self.reserved() {
            return Ok(());
        }
        let mut current = self.lock()?;
        let unwinding = FuseOnUnwind(&self.health);
        let Some(deferred) = self
            .deferred
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        else {
            return Ok(());
        };
        let next = Manifest {
            epoch: deferred.epoch,
            recovery_cut: deferred.last,
            durable_through: deferred.last.max(current.durable_through),
            ..current.clone()
        };
        let result = (deferred.repairs.into_iter())
            .try_for_each(|repair| repair.apply(media))
            .and_then(|()| match deferred.unsealed {
                Some(tip) => {
                    sync_full(media, &tip.name()).and_then(|()| media.sync_namespace(WAL_DIR))
                }
                None => Ok(()),
            })
            .and_then(|()| next.encode())
            .and_then(|bytes| media.atomic_replace(MANIFEST_NAME, &bytes));
        if let Err(error) = result {
            self.health.fuse(&error);
            return Err(error);
        }
        *current = next;
        self.tail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .reset_for_epoch();
        self.reserved.store(true, Ordering::Release);
        drop(unwinding);
        Ok(())
    }
}

/// Fuses the store if dropped while a panic unwinds through a reservation.
struct FuseOnUnwind<'a>(&'a Health);

impl Drop for FuseOnUnwind<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.fuse(&Error::Poisoned);
        }
    }
}
