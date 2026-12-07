use std::collections::TryReserveError;
use std::sync::Arc;

pub(super) const PAGE_BYTES: usize = 4096;

pub(super) struct FrameBytes(FrameStorage);

enum FrameStorage {
    Page(Box<AlignedPage>),
    Payload(Box<[u8]>),
}

#[repr(align(4096))]
struct AlignedPage([u8; PAGE_BYTES]);

impl FrameBytes {
    pub(super) fn allocate(len: usize) -> Result<Arc<Self>, TryReserveError> {
        if len == PAGE_BYTES {
            return Ok(Arc::new(Self(FrameStorage::Page(Box::new(AlignedPage(
                [0; PAGE_BYTES],
            ))))));
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(len)?;
        bytes.resize(len, 0);
        Ok(Arc::new(Self(FrameStorage::Payload(
            bytes.into_boxed_slice(),
        ))))
    }

    pub(super) fn as_slice(&self) -> &[u8] {
        match &self.0 {
            FrameStorage::Page(page) => &page.0,
            FrameStorage::Payload(bytes) => bytes,
        }
    }

    pub(super) fn as_mut_slice(&mut self) -> &mut [u8] {
        match &mut self.0 {
            FrameStorage::Page(page) => &mut page.0,
            FrameStorage::Payload(bytes) => bytes,
        }
    }
}

/// Each shard owns its reusable 4 KiB buffers, including the Arc allocation.
/// Idle slabs use slack from the same budget as resident and loading bytes.
#[derive(Default)]
pub(super) struct PageSlabPool {
    idle: Vec<Arc<FrameBytes>>,
    #[cfg(test)]
    pub(super) reuses: u64,
}

impl PageSlabPool {
    pub(super) fn take(&mut self, requested: usize, idle_budget: usize) -> Option<Arc<FrameBytes>> {
        let slab = if requested == PAGE_BYTES {
            self.idle.pop()
        } else {
            None
        };
        self.idle.truncate(idle_budget / PAGE_BYTES);
        #[cfg(test)]
        if slab.is_some() {
            self.reuses += 1;
        }
        slab
    }

    pub(super) fn recycle(&mut self, bytes: Arc<FrameBytes>) {
        if bytes.as_slice().len() == PAGE_BYTES {
            self.idle.push(bytes);
        }
    }
}
