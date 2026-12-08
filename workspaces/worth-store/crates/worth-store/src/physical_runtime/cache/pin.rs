use std::io;
use std::sync::{Arc, RwLock};

use super::clock::FrameId;
use super::ledger::ExtentGenerationLedger;
use super::slab::FrameBytes;
use super::{FrameAddress, FrameCacheDenial, FrameKey, PhysicalFrameCache, ShardAccess};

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

    #[cfg(test)]
    pub(in crate::physical_runtime) fn share_bytes(&self) -> Arc<FrameBytes> {
        Arc::clone(self.bytes.as_ref().expect("a held pin has bytes"))
    }
    pub(in crate::physical_runtime) fn into_owned(
        mut self,
        cache: &Arc<PhysicalFrameCache>,
        address: FrameAddress,
    ) -> OwnedFramePin {
        assert!(std::ptr::eq(self.shard.state, cache.shard(address).state));
        OwnedFramePin {
            cache: Arc::clone(cache),
            address,
            id: self.id,
            bytes: self.bytes.take(),
        }
    }
}

impl Drop for PinnedFrameGuard<'_> {
    fn drop(&mut self) {
        // Relinquish the shared buffer before the shard can put it back in its pool.
        if let Some(bytes) = self.bytes.take() {
            drop(bytes);
            self.shard.lock().unpin(self.id, self.shard.counters);
        }
    }
}

/// An owned pin can travel with a record cursor across calls.
pub(in crate::physical_runtime) struct OwnedFramePin {
    cache: Arc<PhysicalFrameCache>,
    address: FrameAddress,
    id: FrameId,
    bytes: Option<Arc<FrameBytes>>,
}

impl OwnedFramePin {
    pub(in crate::physical_runtime) fn record_copy(&self, len: usize) {
        self.cache.record_copy(self.address, len);
    }

    pub(in crate::physical_runtime) fn image(&self) -> &FrameBytes {
        self.bytes.as_deref().expect("a held pin has bytes")
    }
}

impl Drop for OwnedFramePin {
    fn drop(&mut self) {
        drop(self.bytes.take());
        let shard = self.cache.shard(self.address);
        shard.lock().unpin(self.id, shard.counters);
    }
}

/// A read whose image is carried by its allocation still uses one pin slot.
pub(in crate::physical_runtime) struct UncachedFramePin {
    cache: Arc<PhysicalFrameCache>,
    address: FrameAddress,
}

impl UncachedFramePin {
    pub(in crate::physical_runtime) fn admit(
        cache: &Arc<PhysicalFrameCache>,
        address: FrameAddress,
    ) -> Result<Self, FrameCacheDenial> {
        cache.budget.pins.acquire(true)?;
        Ok(Self {
            cache: Arc::clone(cache),
            address,
        })
    }

    pub(in crate::physical_runtime) fn record_copy(&self, len: usize) {
        self.cache.record_copy(self.address, len);
    }
}

impl Drop for UncachedFramePin {
    fn drop(&mut self) {
        self.cache.budget.pins.release(1, 1);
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
