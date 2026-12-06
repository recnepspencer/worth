//! Certification-injected member bytes that replace a pinned member on read.
//!
//! Only `certification-test-authority` builds can inject bytes. Every other
//! build carries a zero-sized table that never overrides a read, so the
//! member-read path takes no lock and does no lookup.
use super::chunk_format::ChunkMemberId;

#[cfg(feature = "certification-test-authority")]
#[derive(Clone, Default)]
pub(super) struct CorruptMemberOverrides(
    std::sync::Arc<std::sync::RwLock<std::collections::BTreeMap<ChunkMemberId, Vec<u8>>>>,
);

#[cfg(feature = "certification-test-authority")]
impl CorruptMemberOverrides {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn insert(&self, id: ChunkMemberId, corrupt_bytes: Vec<u8>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, corrupt_bytes);
    }

    pub(super) fn get(&self, id: &ChunkMemberId) -> Option<Vec<u8>> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }
}

#[cfg(not(feature = "certification-test-authority"))]
#[derive(Clone)]
pub(super) struct CorruptMemberOverrides;

#[cfg(not(feature = "certification-test-authority"))]
impl CorruptMemberOverrides {
    pub(super) const fn new() -> Self {
        Self
    }

    #[inline(always)]
    pub(super) fn get(&self, _id: &ChunkMemberId) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(not(feature = "certification-test-authority"))]
const _: () = assert!(std::mem::size_of::<CorruptMemberOverrides>() == 0);
