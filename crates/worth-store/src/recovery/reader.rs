//! Read authority for trees built during recovery. The trees can keep
//! reading the same page table after admission. Only a successful Store
//! open hands out the writable page and blob handles.

use std::sync::Arc;

use crate::{BlobId, BlobStore, Error, PageRef, PagedNodeStore, RootPin};

pub struct RecoveryReader {
    pub(crate) archive_after: Option<u64>,
    pub(crate) archive_release: Option<([u8; 32], [u8; 32])>,
    pub(crate) pages: PagedNodeStore,
    pub(crate) blobs: BlobStore,
}

impl RecoveryReader {
    /// Deployment and release bound to a live enrollment.
    pub fn archive_release(&self) -> Option<([u8; 32], [u8; 32])> {
        self.archive_release
    }
    pub fn archive_after(&self) -> Option<u64> {
        self.archive_after
    }
    pub fn cache_bytes(&self) -> u64 {
        self.pages.cache_pool().envelope().cache_bytes()
    }

    pub fn read(&self, page: PageRef) -> Result<Arc<[u8]>, Error> {
        self.pages.read(page)
    }

    pub fn children(&self, page: PageRef) -> Result<Vec<PageRef>, Error> {
        self.pages.children(page)
    }

    pub fn pin_root(&self, page: PageRef) -> Result<RootPin, Error> {
        self.pages.pin_root(page)
    }

    /// Verify without quarantining damaged bytes on the source media.
    pub fn read_blob(&self, id: BlobId) -> Result<Vec<u8>, Error> {
        self.blobs.read_bytes(id, false)
    }
}
