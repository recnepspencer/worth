use std::collections::TryReserveError;
use std::sync::{Arc, Mutex};
use worth_store_physical_format::integrity::PhysicalIntegrityValidationRecord;

pub(super) const PAGE_BYTES: usize = 4096;
const PAGE_SIZES: [usize; 4] = [PAGE_BYTES, 16 << 10, 32 << 10, 64 << 10];

pub(in crate::physical_runtime) struct FrameBytes {
    storage: FrameStorage,
    validation: Mutex<Option<PhysicalIntegrityValidationRecord>>,
}

enum FrameStorage {
    Page4(Box<AlignedPage<PAGE_BYTES>>),
    Page16(Box<AlignedPage<{ 16 << 10 }>>),
    Page32(Box<AlignedPage<{ 32 << 10 }>>),
    Page64(Box<AlignedPage<{ 64 << 10 }>>),
    Payload(Box<[u8]>),
}

#[repr(align(4096))]
struct AlignedPage<const BYTES: usize>([u8; BYTES]);

impl std::fmt::Debug for FrameBytes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FrameBytes")
            .field("len", &self.as_slice().len())
            .finish()
    }
}

impl std::ops::Deref for FrameBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl FrameBytes {
    pub(super) fn allocate(len: usize) -> Result<Arc<Self>, TryReserveError> {
        let storage = match len {
            PAGE_BYTES => FrameStorage::Page4(Box::new(AlignedPage([0; PAGE_BYTES]))),
            16_384 => FrameStorage::Page16(Box::new(AlignedPage([0; 16 << 10]))),
            32_768 => FrameStorage::Page32(Box::new(AlignedPage([0; 32 << 10]))),
            65_536 => FrameStorage::Page64(Box::new(AlignedPage([0; 64 << 10]))),
            _ => {
                let mut bytes = Vec::new();
                bytes.try_reserve_exact(len)?;
                bytes.resize(len, 0);
                FrameStorage::Payload(bytes.into_boxed_slice())
            }
        };
        Ok(Arc::new(Self::new(storage)))
    }

    fn new(storage: FrameStorage) -> Self {
        Self {
            storage,
            validation: Mutex::new(None),
        }
    }

    pub(in crate::physical_runtime) fn from_payload(bytes: Box<[u8]>) -> Arc<Self> {
        Arc::new(Self::new(FrameStorage::Payload(bytes)))
    }

    pub(in crate::physical_runtime) fn as_slice(&self) -> &[u8] {
        match &self.storage {
            FrameStorage::Page4(page) => &page.0,
            FrameStorage::Page16(page) => &page.0,
            FrameStorage::Page32(page) => &page.0,
            FrameStorage::Page64(page) => &page.0,
            FrameStorage::Payload(bytes) => bytes,
        }
    }

    pub(super) fn as_mut_slice(&mut self) -> &mut [u8] {
        *self
            .validation
            .get_mut()
            .expect("frame validation poisoned") = None;
        match &mut self.storage {
            FrameStorage::Page4(page) => &mut page.0,
            FrameStorage::Page16(page) => &mut page.0,
            FrameStorage::Page32(page) => &mut page.0,
            FrameStorage::Page64(page) => &mut page.0,
            FrameStorage::Payload(bytes) => bytes,
        }
    }

    pub(in crate::physical_runtime) fn validation(
        &self,
    ) -> Option<PhysicalIntegrityValidationRecord> {
        *self.validation.lock().expect("frame validation poisoned")
    }

    pub(in crate::physical_runtime) fn bind_validation(
        &self,
        record: PhysicalIntegrityValidationRecord,
    ) {
        *self.validation.lock().expect("frame validation poisoned") = Some(record);
    }

    pub(in crate::physical_runtime::cache) fn clear_validation(&self) {
        *self.validation.lock().expect("frame validation poisoned") = None;
    }

    pub(in crate::physical_runtime) fn invalidate_validation(
        &self,
        record: PhysicalIntegrityValidationRecord,
    ) {
        let mut validation = self.validation.lock().expect("frame validation poisoned");
        if *validation == Some(record) {
            *validation = None;
        }
    }
}

/// Each shard owns its reusable aligned buffers, including the Arc allocation.
/// Idle slabs use slack from the same budget as resident and loading bytes.
#[derive(Default)]
pub(super) struct PageSlabPool {
    idle: [Vec<Arc<FrameBytes>>; PAGE_SIZES.len()],
    #[cfg(test)]
    pub(super) reuses: u64,
}

impl PageSlabPool {
    pub(super) fn take(&mut self, requested: usize) -> Option<Arc<FrameBytes>> {
        let slab = Self::size_index(requested).and_then(|index| self.idle[index].pop());
        #[cfg(test)]
        if slab.is_some() {
            self.reuses += 1;
        }
        slab
    }

    pub(super) fn discard_idle(&mut self) -> usize {
        self.idle
            .iter_mut()
            .zip(PAGE_SIZES)
            .map(|(pool, bytes)| {
                let released = pool.len() * bytes;
                pool.clear();
                released
            })
            .sum()
    }

    /// Returns the charge that can be released when the slab cannot be reused.
    pub(super) fn recycle(&mut self, bytes: Arc<FrameBytes>) -> usize {
        let length = bytes.as_slice().len();
        if Arc::strong_count(&bytes) == 1
            && !matches!(bytes.storage, FrameStorage::Payload(_))
            && let Some(index) = Self::size_index(length)
        {
            self.idle[index].push(bytes);
            0
        } else {
            length
        }
    }

    fn size_index(size: usize) -> Option<usize> {
        PAGE_SIZES.iter().position(|&page_size| page_size == size)
    }
}
