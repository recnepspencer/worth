use std::io;
use std::sync::{Arc, RwLock};

use super::clock::FrameId;
use super::ledger::ExtentGenerationLedger;
use super::slab::FrameBytes;
use super::{FrameCacheDenial, FrameKey, ShardAccess};

/// A stable, zero-copy view of the bytes acquired at pin time.
#[must_use = "dropping the guard releases its pin"]
pub(in crate::physical_runtime) struct PinnedFrameGuard<'a> {
    shard: ShardAccess<'a>,
    id: FrameId,
    bytes: Option<Arc<FrameBytes>>,
}

impl<'a> PinnedFrameGuard<'a> {
    pub(super) fn new(shard: ShardAccess<'a>, id: FrameId, bytes: Arc<FrameBytes>) -> Self {
        Self {
            shard,
            id,
            bytes: Some(bytes),
        }
    }

    #[cfg(test)]
    pub(in crate::physical_runtime) fn bytes(&self) -> &[u8] {
        self.bytes
            .as_ref()
            .expect("a held pin has bytes")
            .as_slice()
    }

    /// Shares the pinned image with an operation that has its own byte grant.
    pub(in crate::physical_runtime) fn share_bytes(&self) -> Arc<FrameBytes> {
        Arc::clone(self.bytes.as_ref().expect("a held pin has bytes"))
    }
}

impl Drop for PinnedFrameGuard<'_> {
    fn drop(&mut self) {
        // Relinquish the shared buffer before the shard can put it back in its pool.
        drop(self.bytes.take());
        self.shard.lock().unpin(self.id, self.shard.counters);
    }
}

/// A single admission reserves payload bytes until publication or cancellation.
/// Loader errors and unwinding both release the reservation.
pub(super) struct FrameLoad<'a> {
    extent_ledger: &'a RwLock<ExtentGenerationLedger>,
    shard: ShardAccess<'a>,
    id: Option<FrameId>,
    key: FrameKey,
    bytes: Option<Arc<FrameBytes>>,
}

impl<'a> FrameLoad<'a> {
    pub(super) fn new(
        extent_ledger: &'a RwLock<ExtentGenerationLedger>,
        shard: ShardAccess<'a>,
        id: FrameId,
        key: FrameKey,
        bytes: Option<Arc<FrameBytes>>,
    ) -> Self {
        Self {
            extent_ledger,
            shard,
            id: Some(id),
            key,
            bytes,
        }
    }

    pub(super) fn fill(
        mut self,
        load: impl FnOnce(&mut [u8]) -> io::Result<()>,
    ) -> Result<PinnedFrameGuard<'a>, FrameCacheDenial> {
        let bytes = match self.bytes.take() {
            Some(mut bytes) => {
                exclusive_bytes(&mut bytes).fill(0);
                bytes
            }
            None => FrameBytes::allocate(self.key.byte_len())
                .map_err(FrameCacheDenial::AllocationFailed)?,
        };
        self.bytes = Some(bytes);
        load(exclusive_bytes(
            self.bytes.as_mut().expect("reserved buffer"),
        ))
        .map_err(FrameCacheDenial::LoadFailed)?;

        let id = self.id.expect("load reservation is active");
        let ledger = self.key.extent_range().map(|_| {
            self.extent_ledger
                .read()
                .expect("extent generation ledger poisoned")
        });
        let mut state = self.shard.lock();
        // Clone only after the loader's exclusive access to the slab has ended.
        let bytes = Arc::clone(self.bytes.as_ref().expect("loaded buffer"));
        state.finish_load(
            id,
            self.key,
            self.shard.counters,
            &mut self.bytes,
            ledger.as_deref(),
        )?;
        drop(state);
        drop(ledger);
        self.id = None;
        Ok(PinnedFrameGuard::new(self.shard, id, bytes))
    }
}

impl Drop for FrameLoad<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.shard.lock().cancel_load(id, self.bytes.take());
        }
    }
}

fn exclusive_bytes(bytes: &mut Arc<FrameBytes>) -> &mut [u8] {
    Arc::get_mut(bytes)
        .expect("a reserved slab has no shared readers")
        .as_mut_slice()
}
